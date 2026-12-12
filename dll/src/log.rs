//! The patch's diagnostics, written to `2026patch.log` beside the DLL. Reset each launch and capped
//! at 1 MiB. Callers must never log credentials, HTTP paths or queries, key contents or image bytes.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static VERBOSE: AtomicBool = AtomicBool::new(false);
const CAP: u64 = 1024 * 1024;

/// Starts a fresh log at `path`, so even a bad INI leaves a diagnostic.
pub fn begin(path: PathBuf) {
    let _ = std::fs::write(&path, b"");
    *PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
}

pub fn verbose_enabled() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

/// Appends one line, keeping the file under the cap.
pub fn line(message: &str) {
    let guard = PATH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = guard.as_ref() else { return };
    if let Ok(mut file) = OpenOptions::new().append(true).create(true).open(path) {
        if file.metadata().map(|m| m.len()).unwrap_or(CAP) < CAP {
            let _ = writeln!(file, "{message}");
        }
    }
}

/// [`line`] only when verbose diagnostics are on.
pub fn verbose(message: &str) {
    if verbose_enabled() {
        line(message);
    }
}

/// `log!("...", ..)` / `vlog!("...", ..)` wrap [`line`] / [`verbose`] with `format!`.
macro_rules! log {
    ($($t:tt)*) => { $crate::log::line(&format!($($t)*)) };
}
macro_rules! vlog {
    ($($t:tt)*) => { $crate::log::verbose(&format!($($t)*)) };
}
pub(crate) use {log, vlog};
