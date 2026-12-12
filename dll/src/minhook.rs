//! The vendored MinHook's C API, just the parts the patch uses. See `minhook/`.

use std::ffi::c_void;

pub const MH_OK: i32 = 0;
extern "C" {
    fn MH_Initialize() -> i32;
    fn MH_Uninitialize() -> i32;
    fn MH_CreateHook(target: *mut c_void, detour: *mut c_void, original: *mut *mut c_void) -> i32;
    fn MH_QueueEnableHook(target: *mut c_void) -> i32;
    fn MH_ApplyQueued() -> i32;
}

pub fn initialize() -> i32 {
    unsafe { MH_Initialize() }
}

pub fn uninitialize() -> i32 {
    unsafe { MH_Uninitialize() }
}

/// Creates a hook from `target` to `detour`, storing the trampoline that calls the original in
/// `original`, and queues it to be enabled by [`apply_queued`].
///
/// # Safety
/// `target` must be a hookable function in this process and the pointer types must match.
pub unsafe fn create_and_queue(target: *mut c_void, detour: *mut c_void, original: *mut *mut c_void) -> i32 {
    let result = MH_CreateHook(target, detour, original);
    if result != MH_OK {
        return result;
    }
    MH_QueueEnableHook(target)
}

pub fn apply_queued() -> i32 {
    unsafe { MH_ApplyQueued() }
}

