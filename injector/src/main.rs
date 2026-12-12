//! RektRoom's patch injector. Started by `RecRoomScreen.bat` / `RecRoomVR.bat` from the game folder,
//! it checks the folder holds the supported client and valid settings, tells the script it's ready,
//! waits for this folder's `RecRoom.exe` to start, gives the client's retired anti-tamper service
//! the local memory arena it can no longer get from its backend, then loads `2026patch.dll` into it.
//!
//! It only ever attaches to the `RecRoom.exe` in its own folder, never starts or stops the game, and
//! skips a game that already has a patch loaded.
//!
//! ```text
//! Injector.exe                      drop-in: patch the game in this folder
//! Injector.exe --check-install      check the folder and settings, then exit
//! Injector.exe --wait-ready [dir]   wait (30 s) for an injector watching dir to be ready
//! Injector.exe <game-dir> [<dll> [--check-config]]   for testing from a source tree
//! ```

#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    std::process::exit(win::run(std::env::args_os().skip(1).collect()));
    #[cfg(not(windows))]
    {
        eprintln!("The RektRoom patch injector runs on Windows only.");
        std::process::exit(2);
    }
}
