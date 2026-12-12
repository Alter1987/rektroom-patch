//! Every hook the patch installs, and `initialize`, which resolves the game's functions and enables
//! them. Ported from `recflare/patch-2026`'s `Patches.cpp`. All addresses are for client
//! 20260323.14 (see [`crate::methods`] / [`crate::offsets`]).
//!
//! The hooks fall into three groups:
//! * **Routing** points the game at RektRoom: the discovery-host rewrite, certificate scope for the
//!   service domain, and the voice-server public key.
//! * **Launch and stability** fixes behaviour the retired backend broke: the device-ID mismatch
//!   hang, the anti-tamper module-scan exit, a circuits lifecycle crash, a player-property read.
//! * **Restored features** that the backend used to drive: friend requests and import, the handshake
//!   gesture, local-test presence, Roomie no-credit activities, screen-share capture and framerate,
//!   spawner previews, unsigned images, and test-case cache invalidation.
//!
//! Every detour uses the Windows x64 ABI (`extern "system"`) and guards risky game-pointer work with
//! [`crate::seh::guard`], falling back to the original on a fault, exactly as upstream does.

#![allow(clippy::missing_safety_doc)]

use crate::capture::{self, Bounds};
use crate::log::{log, vlog};
use crate::runtime::{self, api, api_entry, gate, hook, in_game};
use crate::seh::guard;
use crate::{methods as m, minhook, offsets as o};
use patch_core::config::Settings;
use patch_core::network::{parse_url, Network};
use patch_core::{presence, wire};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex;

// ---- the resolved game functions and settings, set once in `initialize`, read by the hooks ----

/// An address stored once during init and read by hooks; transmuted to the right fn type at the call
/// site. `usize` is `Sync`, so the whole `State` is, without wrapping raw pointers.
#[derive(Default)]
pub(crate) struct State {
    network: Network,
    voice_key: String,
    screen_fps: i32,

    string_new: usize,
    object_class: usize,
    object_new: usize,
    write_barrier: usize,
    uri_string: usize,
    uri_ctor: usize,
    clear_test_cases: usize,
    invalidate_plans: usize,
    byte_array_new: usize,
    resolve_type: usize,
    initialize_class: usize,
    class_methods: usize,
    method_name: usize,

    send_friend_request: usize,
    receive_gesture: usize,
    gesture_owned_locally: usize,
    gesture_object_exists: usize,
    gesture_hand_transform: usize,
    gesture_transform_position: usize,
    gesture_network_player: usize,
    import_cleanup: usize,
    import_error: usize,
    import_is_selected: usize,
    import_toggle_selected: usize,
    import_event_invoke: usize,
    import_action_ctor: usize,
    import_error_action_ctor: usize,
    all_promise_ctor: usize,
    promise_then: usize,
    promise_error: usize,

    local_account_id: usize,
    local_player_presence: usize,
    roomie_no_credit: usize,
    writer_reserve: usize,

    // MinHook trampolines to the originals (some re-wrapped in a gate for calling).
    friend_request_original: usize,
    toggle_relationship_original: usize,
    gesture_friend_original: usize,
    party_gesture_original: usize,
    import_selected_original: usize,
    heartbeat_invoke: usize,
    send_original: usize,
    certificate_original: usize,
    callback_original: usize,
    offline_original: usize,
    fatal_quit_original: usize,
    duid_original: usize,
    remove_circuit_original: usize,
    roomie_no_energy_original: usize,
    desktop_update_original: usize,
    send_chunk_original: usize,
    serialize_array_original: usize,
    receive_frame_original: usize,
    tachyon_ctor_original: usize,
    connected_original: usize,
    disconnected_original: usize,
    failure_original: usize,
    byte_array_class: AtomicUsize,

    // Spawner-preview originals, called through the shared forwarding gate.
    spawner_load_original: usize,
    spawner_preview_original: usize,
    spawner_update_original: usize,
    spawner_disable_original: usize,
    spawner_destroy_original: usize,
}

static STATE: Mutex<Option<Box<State>>> = Mutex::new(None);
static STATE_PTR: AtomicUsize = AtomicUsize::new(0);

/// The patch state. Only called from hooks, which run after `initialize` has set it.
pub(crate) fn state() -> &'static State {
    unsafe { &*(STATE_PTR.load(Ordering::Acquire) as *const State) }
}

// ---- small IL2CPP helpers ----

pub(crate) unsafe fn read<T: Copy>(base: usize, offset: usize) -> T {
    ((base + offset) as *const T).read()
}

pub(crate) unsafe fn write_at<T>(base: usize, offset: usize, value: T) {
    ((base + offset) as *mut T).write(value);
}

/// Reads an IL2CPP `System.String` into a Rust string (bounded, UTF-16 validated).
pub(crate) unsafe fn string_utf8(string: usize) -> Option<String> {
    if string == 0 {
        return None;
    }
    let length = read::<i32>(string, o::string::LENGTH);
    if !(0..=8192).contains(&length) {
        return None;
    }
    let chars = std::slice::from_raw_parts((string + o::string::CHARACTERS) as *const u16, length as usize);
    String::from_utf16(chars).ok()
}

macro_rules! call {
    ($addr:expr, $ty:ty) => {
        std::mem::transmute::<usize, $ty>($addr)
    };
}

mod friends;
mod spawner;

// ---- routing: send, certificate, callback ----

unsafe extern "system" fn send(request: usize, method: usize) -> usize {
    let s = state();
    guard(|| {
        let field = request + o::http_request::URI;
        let uri = (field as *const usize).read();
        if request == 0 || uri == 0 {
            return;
        }
        let Some(mut url) = string_utf8(call!(s.uri_string, unsafe extern "system" fn(usize, usize) -> usize)(uri, 0)) else { return };
        if s.network.rewrite(&mut url) {
            let value = call!(s.string_new, unsafe extern "system" fn(*const u8) -> usize)(cstr(&url).as_ptr());
            let replacement = call!(s.object_new, unsafe extern "system" fn(usize) -> usize)(call!(s.object_class, unsafe extern "system" fn(usize) -> usize)(uri));
            if value != 0 && replacement != 0 {
                call!(s.uri_ctor, unsafe extern "system" fn(usize, usize, usize))(replacement, value, 0);
                (field as *mut usize).write(replacement);
                call!(s.write_barrier, unsafe extern "system" fn(*mut c_void, *mut c_void))(field as *mut c_void, replacement as *mut c_void);
                vlog!("[HTTP] redirected configured endpoint");
            }
        }
    });
    call!(s.send_original, unsafe extern "system" fn(usize, usize) -> usize)(request, method)
}

unsafe extern "system" fn certificate(instance: usize, certificate: usize, method: usize) {
    let s = state();
    let mut owned = false;
    guard(|| {
        let uri = (instance + o::tls_authentication::TARGET_URI) as *const usize;
        if let Some(url) = string_utf8(call!(s.uri_string, unsafe extern "system" fn(usize, usize) -> usize)(uri.read(), 0)) {
            owned = s.network.disable_certificate_pinning && s.network.owns(&url);
        }
    });
    // Our own hosts under the service domain skip the legacy pin check; everything else is native.
    if owned {
        return;
    }
    call!(s.certificate_original, unsafe extern "system" fn(usize, usize, usize))(instance, certificate, method);
}

unsafe extern "system" fn callback(request: usize, method: usize) {
    let s = state();
    if request != 0 {
        guard(|| {
            let response = read::<usize>(request, o::http_request::RESPONSE);
            let uri = read::<usize>(request, o::http_request::URI);
            let Some(url) = string_utf8(call!(s.uri_string, unsafe extern "system" fn(usize, usize) -> usize)(uri, 0)) else { return };
            let status = if response != 0 { read::<i32>(response, o::http_response::STATUS_CODE) } else { -1 };
            vlog!("[Response] status={status}");
            let path = &url[..url.find(['?', '#']).unwrap_or(url.len())];
            let Some(parsed) = parse_url(path).filter(|_| s.network.owns(path)) else { return };
            let route = &path[parsed.authority_end..];
            let action = path.rsplit('/').next().unwrap_or("");
            // A successful test-case write clears both the case and run caches so the menu refreshes.
            if (200..300).contains(&status)
                && route.starts_with("/api/testcasemanagement/v1/testcase/")
                && matches!(action, "claim" | "unclaim" | "status" | "comment")
                && s.clear_test_cases != 0
                && s.invalidate_plans != 0
            {
                call!(s.clear_test_cases, unsafe extern "system" fn(usize))(0);
                call!(s.invalidate_plans, unsafe extern "system" fn(usize))(0);
                vlog!("[TCM] {action} invalidated case, run and plan caches");
            }
        });
    }
    call!(s.callback_original, unsafe extern "system" fn(usize, usize))(request, method);
}

/// A NUL-terminated byte buffer for `string_new`.
pub(crate) fn cstr(s: &str) -> Vec<u8> {
    s.bytes().chain([0]).collect()
}

// ---- voice key: Tachyon constructor and transport logging ----

unsafe extern "system" fn tachyon_ctor(instance: usize, networking: usize, dependencies: usize, method: usize) {
    let s = state();
    call!(s.tachyon_ctor_original, unsafe extern "system" fn(usize, usize, usize, usize))(instance, networking, dependencies, method);
    if s.voice_key.is_empty() {
        return;
    }
    let rsa = read::<usize>(instance, o::tachyon::RSA_PROVIDER);
    if rsa == 0 {
        return;
    }
    let klass = (rsa as *const usize).read();
    static IMPORT_XML: AtomicUsize = AtomicUsize::new(0);
    if IMPORT_XML.load(Ordering::Relaxed) == 0 {
        IMPORT_XML.store(gate(read::<usize>(klass, o::rsa_class::IMPORT_XML)), Ordering::Relaxed);
    }
    let import = IMPORT_XML.load(Ordering::Relaxed);
    if import != 0 {
        let key = call!(s.string_new, unsafe extern "system" fn(*const u8) -> usize)(cstr(&s.voice_key).as_ptr());
        call!(import, unsafe extern "system" fn(usize, usize, usize))(rsa, key, read::<usize>(klass, o::rsa_class::IMPORT_XML_METHOD));
        log!("[Networking] Tachyon public key imported into verified RSA provider");
    }
}

unsafe extern "system" fn transport_connected(instance: usize, client: u64, method: usize) {
    let s = state();
    call!(s.connected_original, unsafe extern "system" fn(usize, u64, usize))(instance, client, method);
    log!("[Networking] Tachyon room transport connected; client={client}");
}

unsafe extern "system" fn transport_disconnected(instance: usize, client: u64, method: usize) {
    let s = state();
    log!("[Networking] Tachyon room transport disconnected; client={client}");
    call!(s.disconnected_original, unsafe extern "system" fn(usize, u64, usize))(instance, client, method);
}

unsafe extern "system" fn transport_failure(instance: usize, method: usize) {
    let s = state();
    log!("[Networking] Tachyon room transport failed");
    call!(s.failure_original, unsafe extern "system" fn(usize, usize))(instance, method);
}

// ---- launch and stability ----

unsafe extern "system" fn duid_mismatch(instance: usize, mismatched: *mut usize, actual: *mut usize, method: usize) -> bool {
    let s = state();
    let mut original = false;
    // The original only compares; the hang is in its caller. Run it for the log, under a guard
    // because its entry is a relocated stolen-prologue jump.
    let ran = guard(|| original = call!(s.duid_original, unsafe extern "system" fn(usize, *mut usize, *mut usize, usize) -> bool)(instance, mismatched, actual, method));
    if !ran {
        original = false;
    }
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Ordering::Relaxed) {
        log!("[DUID] CheckForDUIDMismatch original={original}; forcing false");
    }
    if !mismatched.is_null() {
        mismatched.write(0);
    }
    if !actual.is_null() {
        actual.write(0);
    }
    false
}

unsafe extern "system" fn module_scan_detected(_closure: usize, _method: usize) {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Ordering::Relaxed) {
        log!("[Exit] patch module-scan exit suppressed (533223478)");
    }
}

unsafe extern "system" fn fatal_quit(reason: i32, message: usize, method: usize) {
    let s = state();
    log!("[Exit] SessionManager.FatalApplicationQuit reason={reason}");
    call!(s.fatal_quit_original, unsafe extern "system" fn(i32, usize, usize))(reason, message, method);
}

unsafe extern "system" fn remove_circuit_function(instance: usize, function_id: i32, method: usize) {
    let s = state();
    // Before the registry at +78 exists there is nothing to remove; initial graph construction can
    // reach this during a Studio scene load. Keep every initialised-state removal native.
    if instance != 0 && read::<usize>(instance, o::circuit_registry::DECLARATIONS) == 0 {
        vlog!("[Circuits] pre-initialization function removal skipped id={function_id}");
        return;
    }
    call!(s.remove_circuit_original, unsafe extern "system" fn(usize, i32, usize))(instance, function_id, method);
}

unsafe extern "system" fn image_verify(data: usize, _signature: usize, _method: usize) -> bool {
    // Accept any image that has data, for operators without the retired signing service.
    data != 0
}

unsafe extern "system" fn set_offline(networking: usize, offline: bool, method: usize) {
    let s = state();
    vlog!("[Networking] Netcode offline={offline}");
    call!(s.offline_original, unsafe extern "system" fn(usize, bool, usize))(networking, offline, method);
}

/// Corrects a player-property type read that uses the room definition types with a player id. Patches
/// a `lea` displacement from the room field (+0x20C8) to the player field (+0x2208). Returns false if
/// the bytes aren't as measured.
unsafe fn fix_player_property_type_read() -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let target = runtime::game() + m::circuits::NEW_PLAYER_PROPERTY_TYPE_READ;
    let expected = [0x49u8, 0x8D, 0x8E, 0xC8, 0x20, 0, 0];
    let corrected = [0x49u8, 0x8D, 0x8E, 0x08, 0x22, 0, 0];
    if std::slice::from_raw_parts(target as *const u8, expected.len()) != expected {
        log!("[Circuits] player property type-read instruction mismatch");
        return false;
    }
    let mut old = 0u32;
    if VirtualProtect(target as *const c_void, corrected.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
        return false;
    }
    std::ptr::copy_nonoverlapping(corrected.as_ptr(), target as *mut u8, corrected.len());
    FlushInstructionCache(GetCurrentProcess(), target as *const c_void, corrected.len());
    let mut ignored = 0u32;
    VirtualProtect(target as *const c_void, corrected.len(), old, &mut ignored);
    log!("[Circuits] player property type read corrected to player definitions");
    true
}

// ---- local-test presence ----

unsafe extern "system" fn apply_heartbeat(response: usize, method: usize) {
    let s = state();
    guard(|| {
        if response == 0 || s.local_account_id == 0 || s.local_player_presence == 0 {
            return;
        }
        let player = call!(s.local_account_id, unsafe extern "system" fn(usize) -> i32)(0);
        if player <= 0 {
            return;
        }
        let pres = call!(s.local_player_presence, unsafe extern "system" fn(i32, usize) -> usize)(player, 0);
        let id = presence::project(response as *mut u8, pres as *mut u8, player, |slot, v| {
            call!(s.write_barrier, unsafe extern "system" fn(*mut c_void, *mut c_void))(slot as *mut c_void, v)
        });
        static REPORTED: AtomicBool = AtomicBool::new(false);
        if id != 0 && !REPORTED.swap(true, Ordering::Relaxed) {
            log!("[Studio] projected heartbeat for local test instance {id}");
        }
    });
    call!(s.heartbeat_invoke, unsafe extern "system" fn(usize, usize))(response, method);
}

// ---- Roomie no-credit activities ----

unsafe extern "system" fn roomie_has_no_energy(instance: usize, method: usize) -> bool {
    let s = state();
    if instance != 0 {
        let controller = read::<usize>(instance, o::roomie_tool::CONTROLLER);
        let manager = if controller != 0 { read::<usize>(controller, o::roomie_controller::MANAGER) } else { 0 };
        if manager != 0 && call!(s.roomie_no_credit, unsafe extern "system" fn(usize, usize) -> bool)(manager, 0) {
            static LOGGED: AtomicBool = AtomicBool::new(false);
            if !LOGGED.swap(true, Ordering::Relaxed) {
                log!("[Roomie] no-credit companion activities enabled; conversation access unchanged");
            }
            return false;
        }
    }
    call!(s.roomie_no_energy_original, unsafe extern "system" fn(usize, usize) -> bool)(instance, method)
}

// A shared IL2CPP getter reads byte +4A for every caller. Only the equipment-wheel call site gets
// the no-credit fallback, identified by its return address. A naked trampoline captures that return
// address ([rsp] at entry) into r8 (the third-argument register) and tail-jumps to the body, which
// then returns straight to the original caller.
#[unsafe(naked)]
unsafe extern "system" fn roomie_wheel_access(instance: usize, method: usize) -> bool {
    core::arch::naked_asm!("mov r8, [rsp]", "jmp {body}", body = sym roomie_wheel_access_body)
}

unsafe extern "system" fn roomie_wheel_access_body(instance: usize, _method: usize, return_address: usize) -> bool {
    let s = state();
    let access = instance != 0 && read::<u8>(instance, o::roomie_manager::CONVERSATION_ACCESS) != 0;
    if !access
        && return_address == runtime::game() + m::roomie::WHEEL_ACCESS_RETURN
        && instance != 0
        && read::<u8>(instance, o::roomie_manager::COMPANION_ACCESS) != 0
        && call!(s.roomie_no_credit, unsafe extern "system" fn(usize, usize) -> bool)(instance, 0)
    {
        vlog!("[Roomie] equipment wheel accepted no-credit companion fallback");
        return true;
    }
    access
}

// ---- screen share ----

unsafe extern "system" fn desktop_update(instance: usize, method: usize) {
    let s = state();
    if s.screen_fps != 0 && instance != 0 {
        for offset in [o::screen_share::PRIMARY_PRESET, o::screen_share::SECONDARY_PRESET] {
            let preset = read::<usize>(instance, offset);
            if preset != 0 {
                write_at::<f32>(preset, o::screen_share_preset::FRAMES_PER_SECOND, s.screen_fps as f32);
            }
        }
    }
    call!(s.desktop_update_original, unsafe extern "system" fn(usize, usize))(instance, method);
}

thread_local! {
    static SENDING_CHUNK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static SCREEN_BYTE_CODE: AtomicI64 = AtomicI64::new(0);

unsafe extern "system" fn send_screen_chunk(instance: usize, method: usize) -> i32 {
    let s = state();
    let previous = SENDING_CHUNK.with(|c| c.replace(true));
    let result = call!(s.send_chunk_original, unsafe extern "system" fn(usize, usize) -> i32)(instance, method);
    SENDING_CHUNK.with(|c| c.set(previous));
    result
}

unsafe extern "system" fn serialize_screen_array(object: usize, type_: usize, handle: *mut wire::WriterHandle, method: usize) {
    let s = state();
    let byte_array_class = s.byte_array_class.load(Ordering::Relaxed);
    let sending = SENDING_CHUNK.with(|c| c.get());
    if !sending || byte_array_class == 0 || object == 0 || read::<usize>(object, 0) != byte_array_class || handle.is_null() {
        call!(s.serialize_array_original, unsafe extern "system" fn(usize, usize, *mut wire::WriterHandle, usize))(object, type_, handle, method);
        return;
    }
    let length = read::<u64>(object, o::byte_array::LENGTH);
    let size = wire::payload_size(length);
    let bytes = std::slice::from_raw_parts((object + o::byte_array::DATA) as *const u8, length as usize);
    let verified = SCREEN_BYTE_CODE.load(Ordering::Relaxed);
    let h = &mut *handle;
    if size > 0
        && verified > 0
        && h.position >= 0
        && h.position <= h.max_capacity
        && size <= h.max_capacity - h.position
        && call!(s.writer_reserve, unsafe extern "system" fn(*mut *mut wire::WriterHandle, i32, usize) -> bool)(&mut (handle as *mut wire::WriterHandle), size, 0)
        && wire::write(&mut *handle, bytes, (verified - 1) as u8)
    {
        return;
    }
    // First packet: let the client encode it, then learn its element-type byte so later packets can
    // be written in bulk.
    let before = h.position;
    call!(s.serialize_array_original, unsafe extern "system" fn(usize, usize, *mut wire::WriterHandle, usize))(object, type_, handle, method);
    let h = &mut *handle;
    if verified == 0 && size > 0 && before >= 0 && h.position >= before && h.position <= h.capacity && !h.buffer.is_null() {
        let written = std::slice::from_raw_parts(h.buffer.add(before as usize), (h.position - before) as usize);
        if wire::matches(written, bytes) {
            let code = written[4];
            let _ = SCREEN_BYTE_CODE.compare_exchange(0, code as i64 + 1, Ordering::Relaxed, Ordering::Relaxed);
            log!("[DesktopCapture] native byte-array wire verified; code={code}; bulk serialization enabled");
        }
    }
}

unsafe extern "system" fn receive_screen_frame(instance: usize, bytes: usize, method: usize) {
    let s = state();
    call!(s.receive_frame_original, unsafe extern "system" fn(usize, usize, usize))(instance, bytes, method);
}

unsafe extern "system" fn capture_desktop(display: i32, width: i32, quality: i32, _method: usize) -> usize {
    let s = state();
    if s.byte_array_class.load(Ordering::Relaxed) == 0 {
        let type_slot = runtime::game() + m::metadata::BYTE_ARRAY_TYPE_SLOT;
        call!(s.resolve_type, unsafe extern "system" fn(*mut usize))(type_slot as *mut usize);
        s.byte_array_class.store((type_slot as *const usize).read(), Ordering::Relaxed);
        capture::start_gdiplus();
    }
    let bounds = desktop_bounds(s, display);
    let (jpeg, timing) = match capture::encode(bounds, width, quality) {
        Some(result) => result,
        None => (Vec::new(), capture::Timing::default()),
    };
    capture::log_backend(timing, jpeg.len());
    let array = call!(s.byte_array_new, unsafe extern "system" fn(usize, usize) -> usize)(s.byte_array_class.load(Ordering::Relaxed), jpeg.len());
    if array != 0 && !jpeg.is_empty() {
        std::ptr::copy_nonoverlapping(jpeg.as_ptr(), (array + o::byte_array::DATA) as *mut u8, jpeg.len());
    }
    array
}

/// Reads the client's monitor rectangle for `display` via its native bounds method.
unsafe fn desktop_bounds(s: &State, display: i32) -> Bounds {
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }
    let mut rect = Rect::default();
    call!(s.desktop_bounds_fn(), unsafe extern "system" fn(*mut Rect, i32, usize) -> *mut Rect)(&mut rect, display, 0);
    Bounds { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
}

impl State {
    fn desktop_bounds_fn(&self) -> usize {
        DESKTOP_BOUNDS.load(Ordering::Relaxed)
    }
}
static DESKTOP_BOUNDS: AtomicUsize = AtomicUsize::new(0);

// ---- initialize ----

/// Resolves the game functions and enables the hooks. Returns 0 on success, or the upstream status
/// code on failure (and leaves no hooks installed).
pub fn initialize(settings: &Settings) -> u32 {
    if !runtime::init_modules() {
        return 2;
    }
    let mut st = Box::new(State::default());
    st.network = settings.network.clone();
    st.voice_key = settings.voice_key_xml.clone();
    st.screen_fps = settings.frames_per_second;

    // Wait up to 5s for IL2CPP's string allocator slot to point into the game image.
    let start = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    while !in_game(api_entry(176)) && unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } < start + 5000 {
        unsafe { windows_sys::Win32::System::Threading::Sleep(1) };
    }

    st.string_new = api(176);
    st.object_class = api(132);
    st.object_new = api(135);
    st.class_methods = api(124);
    st.method_name = api(110);
    st.write_barrier = gate(runtime::game() + m::il2cpp::WRITE_BARRIER);
    st.uri_string = gate(runtime::game() + m::uri::TO_STRING);
    st.uri_ctor = gate(runtime::game() + m::uri::CONSTRUCTOR);
    st.clear_test_cases = gate(runtime::game() + m::test_cases::CLEAR_CASES_AND_RUNS);
    st.invalidate_plans = gate(runtime::game() + m::test_cases::INVALIDATE_PLANS);
    if [st.string_new, st.object_class, st.object_new, st.write_barrier, st.uri_string, st.uri_ctor, st.clear_test_cases, st.invalidate_plans].contains(&0) {
        log!("[Build] API gates unavailable");
        return 3;
    }
    if minhook::initialize() != minhook::MH_OK {
        return 4;
    }

    DESKTOP_BOUNDS.store(gate(runtime::game() + m::desktop_capture::BOUNDS), Ordering::Relaxed);
    st.byte_array_new = gate(runtime::game() + m::il2cpp::BYTE_ARRAY_NEW);
    st.resolve_type = gate(runtime::game() + m::il2cpp::RESOLVE_TYPE);
    st.initialize_class = gate(runtime::game() + m::il2cpp::INITIALIZE_CLASS);
    st.send_friend_request = gate(runtime::game() + m::friends::SEND_REQUEST);
    st.receive_gesture = gate(runtime::game() + m::friends::RECEIVE_GESTURE_REQUEST);
    st.gesture_owned_locally = gate(runtime::game() + m::friends::OWNED_LOCALLY);
    st.gesture_object_exists = gate(runtime::game() + m::friends::OBJECT_EXISTS);
    st.gesture_hand_transform = gate(runtime::game() + m::friends::HAND_TRANSFORM);
    st.gesture_transform_position = gate(runtime::game() + m::friends::TRANSFORM_POSITION);
    st.gesture_network_player = gate(runtime::game() + m::friends::NETWORK_PLAYER);
    st.import_cleanup = gate(runtime::game() + m::friends::IMPORT_CLEANUP);
    st.import_error = gate(runtime::game() + m::friends::IMPORT_ERROR);
    st.import_is_selected = gate(runtime::game() + m::friends::IMPORT_IS_SELECTED);
    st.import_toggle_selected = gate(runtime::game() + m::friends::IMPORT_TOGGLE_SELECTED);
    st.import_event_invoke = gate(runtime::game() + m::friends::IMPORT_EVENT_INVOKE);
    st.import_action_ctor = gate(runtime::game() + m::friends::ACTION_CONSTRUCTOR);
    st.import_error_action_ctor = gate(runtime::game() + m::friends::ERROR_ACTION_CONSTRUCTOR);
    st.all_promise_ctor = gate(runtime::game() + m::friends::ALL_PROMISE_CONSTRUCTOR);
    st.promise_then = gate(runtime::game() + m::friends::PROMISE_THEN);
    st.promise_error = gate(runtime::game() + m::friends::PROMISE_ERROR);

    // Publish the state before enabling any hook.
    STATE_PTR.store(st.as_ref() as *const State as usize, Ordering::Release);
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(st);

    let status = install_hooks(settings);
    if status != 0 {
        minhook::uninitialize();
        STATE_PTR.store(0, Ordering::Release);
        return status;
    }
    let result = minhook::apply_queued();
    log!("[Build] hooks enabled status={result}");
    if result == minhook::MH_OK {
        if !settings.voice_key_xml.is_empty() {
            log!("[Networking] Tachyon public key configured; matchmaking supplies the endpoint");
        }
        0
    } else {
        6
    }
}

/// Creates and queues every hook. Returns 0, or the status code of the first failure.
fn install_hooks(settings: &Settings) -> u32 {
    let ptr = |p: &usize| p as *const usize as *mut *mut c_void;
    // Safety: STATE is set; we take a &mut to fill the originals as MinHook reports them.
    let st = unsafe { &mut *(STATE_PTR.load(Ordering::Acquire) as *mut State) };
    unsafe {
        // Routing.
        if !hook(m::http::SEND_REQUEST, send as *mut c_void, ptr(&st.send_original), "HTTPManager.SendRequest")
            || !hook(m::http::NOTIFY_SERVER_CERTIFICATE, certificate as *mut c_void, ptr(&st.certificate_original), "Tls.NotifyServerCertificate")
            || !hook(m::http::CALL_CALLBACK, callback as *mut c_void, ptr(&st.callback_original), "HTTPRequest.CallCallback")
        {
            return 5;
        }
        // Launch and stability.
        if !hook(m::session::FATAL_QUIT, fatal_quit as *mut c_void, ptr(&st.fatal_quit_original), "Session.FatalApplicationQuit")
            || !hook(m::session::MODULE_SCAN_DETECTED, module_scan_detected as *mut c_void, std::ptr::null_mut(), "CheatManager.ModuleScanDetected")
            || !hook(m::circuits::REMOVE_FUNCTION, remove_circuit_function as *mut c_void, ptr(&st.remove_circuit_original), "CircuitsV2.RemoveFunction")
        {
            return 5;
        }
        if settings.suppress_duid_mismatch && !hook(m::session::CHECK_FOR_DUID_MISMATCH, duid_mismatch as *mut c_void, ptr(&st.duid_original), "CheatManager.CheckForDUIDMismatch") {
            return 5;
        }
        if settings.network.allow_unsigned_images && !hook(m::images::VERIFY, image_verify as *mut c_void, std::ptr::null_mut(), "Images.Verify") {
            return 5;
        }
        if settings.verbose && !hook(m::netcode::SET_OFFLINE, set_offline as *mut c_void, ptr(&st.offline_original), "Netcode.SetOffline") {
            return 5;
        }
        // Local-test presence.
        st.local_account_id = gate(runtime::game() + m::local_testing::LOCAL_ACCOUNT_ID);
        st.local_player_presence = gate(runtime::game() + m::local_testing::PLAYER_PRESENCE);
        if st.local_account_id == 0 || st.local_player_presence == 0 || !hook(m::local_testing::APPLY_HEARTBEAT, apply_heartbeat as *mut c_void, ptr(&st.heartbeat_invoke), "Matchmaking.LocalTestHeartbeat") {
            return 5;
        }
        st.heartbeat_invoke = gate(st.heartbeat_invoke);
        if st.heartbeat_invoke == 0 {
            return 5;
        }
        // Roomie no-credit.
        st.roomie_no_credit = gate(runtime::game() + m::roomie::IS_IN_NO_CREDIT_MODE);
        if st.roomie_no_credit == 0
            || !hook(m::roomie::HAS_NO_ENERGY, roomie_has_no_energy as *mut c_void, ptr(&st.roomie_no_energy_original), "RoomieTool.NoCreditActivities")
            || !hook(m::roomie::WHEEL_ACCESS, roomie_wheel_access as *mut c_void, std::ptr::null_mut(), "Roomie.EquipmentWheelAccess")
        {
            return 5;
        }
        st.roomie_no_energy_original = gate(st.roomie_no_energy_original);
        if st.roomie_no_energy_original == 0 {
            return 5;
        }
        // Screen share.
        if !hook(m::desktop_capture::CAPTURE, capture_desktop as *mut c_void, std::ptr::null_mut(), "DesktopCapture.WindowsJPEG") {
            return 5;
        }
        st.writer_reserve = gate(runtime::game() + m::desktop_capture::WRITER_RESERVE);
        if st.writer_reserve == 0
            || !hook(m::desktop_capture::SEND_CHUNK, send_screen_chunk as *mut c_void, ptr(&st.send_chunk_original), "DesktopCapture.SendChunk")
            || !hook(m::desktop_capture::SERIALIZE_ARRAY, serialize_screen_array as *mut c_void, ptr(&st.serialize_array_original), "DesktopCapture.BulkByteArray")
        {
            return 5;
        }
        st.send_chunk_original = gate(st.send_chunk_original);
        st.serialize_array_original = gate(st.serialize_array_original);
        if st.send_chunk_original == 0 || st.serialize_array_original == 0 {
            return 5;
        }
        if settings.verbose {
            if !hook(m::desktop_capture::RECEIVE_FRAME, receive_screen_frame as *mut c_void, ptr(&st.receive_frame_original), "DesktopCapture.ReceiveFrameTiming") {
                return 5;
            }
            st.receive_frame_original = gate(st.receive_frame_original);
            if st.receive_frame_original == 0 {
                return 5;
            }
        }
        if st.screen_fps != 0 && !hook(m::desktop_capture::UPDATE, desktop_update as *mut c_void, ptr(&st.desktop_update_original), "DesktopCapture.RefreshRate") {
            return 5;
        }
        // Voice key.
        if !settings.voice_key_xml.is_empty() {
            if !hook(m::tachyon::CONSTRUCTOR, tachyon_ctor as *mut c_void, ptr(&st.tachyon_ctor_original), "Tachyon.ctor.ConfiguredKey") {
                return 9;
            }
            if !hook(m::tachyon::CONNECTED, transport_connected as *mut c_void, ptr(&st.connected_original), "Tachyon.OnClientConnected")
                || !hook(m::tachyon::DISCONNECTED, transport_disconnected as *mut c_void, ptr(&st.disconnected_original), "Tachyon.OnClientDisconnected")
                || !hook(m::tachyon::FAILURE, transport_failure as *mut c_void, ptr(&st.failure_original), "Tachyon.OnTransportFailure")
            {
                return 8;
            }
        }
        // Friends and gestures.
        if !friends::install(st) {
            return 5;
        }
        // The byte patch and spawner previews run after all hooks are queued.
        if !fix_player_property_type_read() {
            return 5;
        }
        if !spawner::install(st) {
            return 5;
        }
    }
    0
}
