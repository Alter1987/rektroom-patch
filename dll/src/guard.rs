//! Repeats the fingerprint check against the modules loaded into *this* process before any address
//! is used, so a hand-loaded DLL can't slip past the injector's on-disk check.

use patch_core::fingerprint::{matches_path, SUPPORTED_MODULES};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The on-disk path of the loaded module `name`, if it's loaded.
fn loaded_module_path(name: &str) -> Option<PathBuf> {
    unsafe {
        let module = GetModuleHandleW(wide(name).as_ptr());
        if module.is_null() {
            return None;
        }
        let mut buffer = [0u16; 32768];
        let length = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32);
        if length == 0 || length as usize >= buffer.len() {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
    }
}

/// Whether every supported module loaded into this process matches its fingerprint.
pub fn supports_loaded_client() -> bool {
    SUPPORTED_MODULES.iter().all(|(name, hash)| loaded_module_path(name).is_some_and(|path| matches_path(&path, hash)))
}
