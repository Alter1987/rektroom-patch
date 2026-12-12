//! The machinery the hooks are built on: module bases, the small executable "gates" that let the
//! patch call the game's own IL2CPP functions with the Windows x64 ABI, and the MinHook wrapper.
//!
//! All of this is measured against client 20260323.14 and is deeply unsafe: it writes executable
//! stubs into a zero-filled region of UnityPlayer and relies on exact field and code layouts. It is
//! initialised once, on the DLL's worker thread, before any hook callback can run.

use crate::log::{log, vlog};
use crate::methods::{game_assembly, unity};
use crate::minhook;
use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::sync::Mutex;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{VirtualAlloc, VirtualProtect, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// At most this many 32-byte gate slots may be used in Unity's arena.
const GATE_LIMIT: usize = 60;

/// The module bases and gate allocation cursor, filled in by [`init_modules`].
struct Runtime {
    game: usize,
    unity: usize,
    gate_count: usize,
    /// The 64-byte forwarding gate used by the spawner-preview native calls.
    shared_gate: usize,
}

static RUNTIME: Mutex<Runtime> = Mutex::new(Runtime { game: 0, unity: 0, gate_count: 0, shared_gate: 0 });

fn with<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    f(&mut RUNTIME.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The base address of `GameAssembly.dll` (0 before init).
pub fn game() -> usize {
    with(|r| r.game)
}

/// Whether `address` is inside the fingerprinted GameAssembly image.
pub fn in_game(address: usize) -> bool {
    let base = game();
    base != 0 && address >= base && address < base + game_assembly::IMAGE_SIZE
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Records the game and Unity module bases. Returns false if either isn't loaded.
pub fn init_modules() -> bool {
    unsafe {
        let game = GetModuleHandleW(wide("GameAssembly.dll").as_ptr()) as usize;
        let unity = GetModuleHandleW(wide("UnityPlayer.dll").as_ptr()) as usize;
        if game == 0 || unity == 0 {
            return false;
        }
        with(|r| {
            r.game = game;
            r.unity = unity;
        });
        true
    }
}

/// The base address of module `name` in this process, or 0. Available for future hooks.
#[allow(dead_code)]
pub fn module_base(name: &str) -> usize {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0);
        if snapshot == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let want = name.to_uppercase();
        let mut base = 0;
        let mut more = Module32FirstW(snapshot, &mut entry) != 0;
        while more {
            let end = entry.szModule.iter().position(|&c| c == 0).unwrap_or(entry.szModule.len());
            if OsString::from_wide(&entry.szModule[..end]).to_string_lossy().to_uppercase() == want {
                base = entry.modBaseAddr as usize;
                break;
            }
            more = Module32NextW(snapshot, &mut entry) != 0;
        }
        windows_sys::Win32::Foundation::CloseHandle(snapshot);
        base
    }
}

/// Writes `code` into the zero-filled 32-byte slot at `slot`, leaving it executable. Returns false
/// if the slot isn't zero or protection can't be changed.
unsafe fn write_slot(slot: usize, code: &[u8]) -> bool {
    let bytes = std::slice::from_raw_parts(slot as *const u8, 32);
    if bytes.iter().any(|&b| b != 0) {
        return false;
    }
    let mut old = 0u32;
    if VirtualProtect(slot as *const c_void, 32, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
        return false;
    }
    std::ptr::copy_nonoverlapping(code.as_ptr(), slot as *mut u8, code.len());
    FlushInstructionCache(GetCurrentProcess(), slot as *const c_void, code.len());
    let mut ignored = 0u32;
    VirtualProtect(slot as *const c_void, 32, old, &mut ignored);
    true
}

/// A gate that calls `source` with the Windows x64 register ABI and 0x28 of shadow space. Returns
/// its address, or 0 when the arena is exhausted. Only register arguments are forwarded.
pub fn gate(source: usize) -> usize {
    with(|r| {
        if r.gate_count >= GATE_LIMIT {
            return 0;
        }
        let slot = r.unity + unity::CALL_GATE_ARENA + 32 * r.gate_count;
        // sub rsp,0x28; mov rax,source; call rax; add rsp,0x28; ret
        let mut code = [0x48u8, 0x83, 0xEC, 0x28, 0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3, 0];
        code[6..14].copy_from_slice(&source.to_le_bytes());
        if unsafe { write_slot(slot, &code[..21]) } {
            r.gate_count += 1;
            slot
        } else {
            0
        }
    })
}

/// Wraps the Unity API-table entry `slot` in a [`gate`], but only when it points into the game image.
pub fn api(slot: usize) -> usize {
    let source = with(|r| unsafe { *((r.unity + unity::API_TABLE) as *const usize).add(slot) });
    if in_game(source) {
        gate(source)
    } else {
        0
    }
}

/// The 176th API-table entry, used as the readiness signal that IL2CPP is up.
pub fn api_entry(slot: usize) -> usize {
    with(|r| unsafe { *((r.unity + unity::API_TABLE) as *const usize).add(slot) })
}

/// Builds the 64-byte shared forwarding gate used for spawner-preview native calls, which forwards
/// up to eight arguments (stack ones included) through R10. Returns false if the arena is exhausted.
pub fn init_shared_gate() -> bool {
    with(|r| {
        if r.shared_gate != 0 {
            return true;
        }
        if r.gate_count + 2 > GATE_LIMIT {
            return false;
        }
        let slot = r.unity + unity::CALL_GATE_ARENA + 32 * r.gate_count;
        let mut code: Vec<u8> = vec![0x48, 0x83, 0xEC, 0x48];
        for i in 0..4 {
            let source = 0x70 + 8 * i;
            if source < 128 {
                code.extend([0x48, 0x8B, 0x44, 0x24, source as u8]);
            } else {
                code.extend([0x48, 0x8B, 0x84, 0x24, source as u8, 0, 0, 0]);
            }
            code.extend([0x48, 0x89, 0x44, 0x24, (0x20 + 8 * i) as u8]);
        }
        code.extend([0x41, 0xFF, 0xD2, 0x48, 0x83, 0xC4, 0x48, 0xC3]);
        if code.len() > 64 {
            return false;
        }
        // The slot sits in executable Unity code; take it RWX, write, restore.
        let mut old = 0u32;
        unsafe {
            if VirtualProtect(slot as *const c_void, 64, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return false;
            }
            let existing = std::slice::from_raw_parts(slot as *const u8, 64);
            if existing.iter().any(|&b| b != 0) {
                let mut ignored = 0u32;
                VirtualProtect(slot as *const c_void, 64, old, &mut ignored);
                return false;
            }
            std::ptr::copy_nonoverlapping(code.as_ptr(), slot as *mut u8, code.len());
            FlushInstructionCache(GetCurrentProcess(), slot as *const c_void, 64);
            let mut ignored = 0u32;
            VirtualProtect(slot as *const c_void, 64, old, &mut ignored);
        }
        r.shared_gate = slot;
        r.gate_count += 2;
        true
    })
}

/// A standalone (heap-allocated) thunk that tail-jumps into the shared gate with R10 set to
/// `address`, for calling a spawner-preview original through the shared forwarder.
pub fn native_thunk(address: usize) -> usize {
    let shared = with(|r| r.shared_gate);
    if shared == 0 {
        return 0;
    }
    // mov r10,address; mov rax,shared; jmp rax
    let mut code = [0x49u8, 0xBA, 0, 0, 0, 0, 0, 0, 0, 0, 0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0];
    code[2..10].copy_from_slice(&address.to_le_bytes());
    code[12..20].copy_from_slice(&shared.to_le_bytes());
    unsafe {
        let block = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if block.is_null() {
            return 0;
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), block as *mut u8, code.len());
        let mut old = 0u32;
        if VirtualProtect(block, code.len(), PAGE_EXECUTE_READ, &mut old) == 0 {
            return 0;
        }
        FlushInstructionCache(GetCurrentProcess(), block, code.len());
        block as usize
    }
}

/// Creates and queues a hook at game RVA `rva` to `detour`, storing the trampoline in `original`.
///
/// # Safety
/// `detour` and `original` must match the hooked function's signature.
pub unsafe fn hook(rva: usize, detour: *mut c_void, original: *mut *mut c_void, name: &str) -> bool {
    let target = (game() + rva) as *mut c_void;
    let result = minhook::create_and_queue(target, detour, original);
    if result != minhook::MH_OK {
        log!("[Hook] {name} failed status={result}");
    } else {
        vlog!("[Hook] {name} rva={rva:X} status={result}");
    }
    result == minhook::MH_OK
}
