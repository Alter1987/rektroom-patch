//! Spawner (UGC template) previews that start while a room is still loading are held until the load
//! finishes, so they don't race the room's own construction. The waiting is in
//! [`patch_core::schedule`]; this installs the five hooks that drive it.
//!
//! These targets are matched against their decrypted runtime prologue bytes (the on-disk
//! GameAssembly code is encrypted), and the originals are called through the shared forwarding gate.

use super::{read, state, State};
use crate::log::{log, vlog};
use crate::minhook::MH_OK;
use crate::runtime::{self, game, init_shared_gate, native_thunk};
use crate::{methods::spawner_previews as m, offsets::spawner_previews as o, seh::guard};
use patch_core::schedule;
use std::ffi::c_void;

static SCHEDULE: schedule::State = schedule::State::new();

unsafe fn initial_serialized_preview(spawner: usize) -> bool {
    let mut yes = false;
    guard(|| {
        yes = spawner != 0
            && read::<usize>(spawner, o::SERIALIZED_TEMPLATE) != 0
            && read::<usize>(spawner, o::GRAPH_BINDING) != 0
            && read::<u8>(spawner, o::PREVIEW_ENABLED) != 0
            && read::<u8>(spawner, o::PREVIEW_IN_PROGRESS) == 0;
    });
    yes
}

/// Reads the async state's value, owner and inner task; returns whether the owner is set.
unsafe fn load_state(state_obj: usize) -> Option<(i32, usize, usize)> {
    let mut result = None;
    guard(|| {
        let value = read::<i32>(state_obj, o::ASYNC_STATE);
        let owner = read::<usize>(state_obj, o::LOAD_OWNER);
        let task = read::<usize>(state_obj, o::INNER_TASK);
        if owner != 0 {
            result = Some((value, owner, task));
        }
    });
    result
}

unsafe fn load_succeeded(task: usize) -> bool {
    let mut ok = false;
    guard(|| ok = task != 0 && (read::<u32>(task, o::TASK_FLAGS) & 0x1600000) == 0x1000000);
    ok
}

unsafe extern "system" fn load_move_next(state_obj: usize, method: usize) {
    let s = state();
    let known = load_state(state_obj);
    if let Some((-1, owner, _)) = known {
        SCHEDULE.begin(owner);
    }
    let returned = guard(|| call!(s.spawner_load_original, unsafe extern "system" fn(usize, usize))(state_obj, method));
    if let Some((_, owner, _)) = known {
        if !returned {
            SCHEDULE.finish(owner, false);
        } else if let Some((-2, owner, task)) = load_state(state_obj) {
            SCHEDULE.finish(owner, load_succeeded(task));
        }
    }
}

unsafe extern "system" fn master_update_preview(spawner: usize, method: usize) {
    let s = state();
    // Defer before any async request begins, so there's nothing to time out or duplicate.
    if initial_serialized_preview(spawner) && SCHEDULE.defer(spawner) {
        vlog!("[Circuits] deferred initial spawner preview during room load");
        return;
    }
    SCHEDULE.cancel(spawner);
    call!(s.spawner_preview_original, unsafe extern "system" fn(usize, usize))(spawner, method);
}

unsafe extern "system" fn update(spawner: usize, method: usize) {
    let s = state();
    call!(s.spawner_update_original, unsafe extern "system" fn(usize, usize))(spawner, method);
    if SCHEDULE.take(spawner) && initial_serialized_preview(spawner) {
        vlog!("[Circuits] resuming initial spawner preview after room load");
        call!(s.spawner_preview_original, unsafe extern "system" fn(usize, usize))(spawner, 0);
    }
}

unsafe extern "system" fn disable(spawner: usize, method: usize) {
    let s = state();
    SCHEDULE.cancel(spawner);
    call!(s.spawner_disable_original, unsafe extern "system" fn(usize, usize))(spawner, method);
}

unsafe extern "system" fn destroy(spawner: usize, method: usize) {
    let s = state();
    SCHEDULE.cancel(spawner);
    call!(s.spawner_destroy_original, unsafe extern "system" fn(usize, usize))(spawner, method);
}

/// Decrypted runtime prologue bytes for each target on client 20260323.14.
const LOAD: [u8; 16] = [0x48, 0x89, 0x4C, 0x24, 0x08, 0x53, 0x56, 0x57, 0x41, 0x56, 0x41, 0x57, 0x48, 0x81, 0xEC, 0xB0];
const PREVIEW: [u8; 16] = [0x48, 0x89, 0x5C, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x60, 0x80, 0x3D, 0x24, 0x28, 0x67, 0x0E];
const UPDATE: [u8; 16] = [0x40, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x80, 0x3D, 0x85, 0xE8, 0x66, 0x0E, 0, 0x48, 0x8B, 0xD9];
const DISABLE: [u8; 16] = [0x40, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x80, 0x3D, 0x9F, 0x12, 0x67, 0x0E, 0, 0x48, 0x8B, 0xD9];
const DESTROY: [u8; 16] = [0x48, 0x89, 0x5C, 0x24, 0x10, 0x48, 0x89, 0x74, 0x24, 0x20, 0x48, 0x89, 0x4C, 0x24, 0x08, 0x57];

/// Verifies the prologues, builds the shared forwarding gate, then hooks the five methods, storing
/// each original as a thunk that forwards through that gate.
pub(crate) fn install(st: &mut State) -> bool {
    let entries: [(usize, &[u8], *mut c_void, &mut usize, &str); 5] = [
        (m::LOAD_MOVE_NEXT, &LOAD, load_move_next as *mut c_void, &mut st.spawner_load_original, "Circuits.SpawnerPreview.RoomLoad"),
        (m::MASTER_UPDATE_PREVIEW, &PREVIEW, master_update_preview as *mut c_void, &mut st.spawner_preview_original, "Circuits.SpawnerPreview.Defer"),
        (m::UPDATE, &UPDATE, update as *mut c_void, &mut st.spawner_update_original, "Circuits.SpawnerPreview.Update"),
        (m::DISABLE, &DISABLE, disable as *mut c_void, &mut st.spawner_disable_original, "Circuits.SpawnerPreview.Disable"),
        (m::DESTROY, &DESTROY, destroy as *mut c_void, &mut st.spawner_destroy_original, "Circuits.SpawnerPreview.Destroy"),
    ];
    unsafe {
        for (rva, bytes, _, _, name) in &entries {
            if std::slice::from_raw_parts((game() + rva) as *const u8, bytes.len()) != *bytes {
                log!("[Circuits] spawner preview instruction mismatch: {name}");
                return false;
            }
        }
        if !init_shared_gate() {
            log!("[Circuits] spawner preview native-call bridge unavailable");
            return false;
        }
        for (rva, _, detour, original_slot, name) in entries {
            let mut original: *mut c_void = std::ptr::null_mut();
            let target = (game() + rva) as *mut c_void;
            if crate::minhook::create_and_queue(target, detour, &mut original) != MH_OK {
                log!("[Hook] {name} failed");
                return false;
            }
            *original_slot = native_thunk(original as usize);
            if *original_slot == 0 {
                return false;
            }
        }
    }
    let _ = runtime::game;
    true
}
