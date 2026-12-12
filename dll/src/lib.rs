//! `2026patch.dll`: RektRoom's game patch. The injector loads it into Rec Room 20260323.14 after
//! giving the client's retired anti-tamper service a memory arena; this library then points the game
//! at RektRoom (`2026patch.ini`) and restores the features the official backend used to drive. See
//! [`patches`] for the hooks.
//!
//! `DllMain` starts a worker thread and returns at once: file work, fingerprint hashing and hook
//! installation must not run under the Windows loader lock. The DLL is process-lifetime; it never
//! unloads or unhooks.
#![cfg(windows)]

mod log;
mod capture;
mod guard;
mod minhook;
mod patches;
mod runtime;
mod seh;

use crate::log::log;
use patch_core::config;
use patch_core::{fingerprint, methods, offsets};
use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{HMODULE, TRUE};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};
use windows_sys::Win32::System::Threading::{CreateThread, GetCurrentProcess};

/// Returns the folder the DLL was loaded from, resolving its own module path.
unsafe fn dll_folder(module: HMODULE) -> Option<PathBuf> {
    let mut buffer = [0u16; 32768];
    let length = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32);
    if length == 0 || length as usize >= buffer.len() {
        return None;
    }
    PathBuf::from(OsString::from_wide(&buffer[..length as usize])).parent().map(std::path::Path::to_path_buf)
}

/// The worker started from `DllMain`: load the log and settings, re-check the loaded client's
/// fingerprints, then install the hooks. Returns a status for the log only.
unsafe extern "system" fn initialize_patch(parameter: *mut c_void) -> u32 {
    let module = parameter as HMODULE;
    let Some(directory) = dll_folder(module) else {
        windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW([0u16].as_ptr());
        return 7;
    };
    log::begin(directory.join("2026patch.log"));

    let key_file = std::env::var_os(config::VOICE_KEY_FILE_VAR).map(PathBuf::from);
    let settings = match config::load(&directory.join("2026patch.ini"), key_file.as_deref()) {
        Ok(settings) => settings,
        Err(e) => {
            log!("[Config] {e}");
            return 7;
        }
    };
    log::set_verbose(settings.verbose);
    log!("[Build] Native {} patch", fingerprint::CLIENT_VERSION);

    // A hand-loaded DLL must not slip past the injector's on-disk fingerprint check.
    if !guard::supports_loaded_client() {
        log!("[Build] fingerprint mismatch; no hooks installed");
        return 1;
    }
    let status = patches::initialize(&settings);
    if status != 0 {
        log!("[Build] initialization failed status={status}");
    }
    status
}

#[no_mangle]
pub extern "system" fn DllMain(instance: HMODULE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        unsafe {
            windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls(instance);
            let worker = CreateThread(std::ptr::null(), 0, Some(initialize_patch), instance as *mut c_void, 0, std::ptr::null_mut());
            if worker.is_null() {
                return 0;
            }
            windows_sys::Win32::Foundation::CloseHandle(worker);
        }
    } else if reason == DLL_PROCESS_DETACH {
        // Process-lifetime: never unhook or shut down under the loader lock.
        let _ = GetCurrentProcess;
    }
    TRUE
}
