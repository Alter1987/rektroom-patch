use patch_core::{config, fingerprint, methods::referee, ready};
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::SetConsoleTitleW;
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW, MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW, GetProcAddress, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows_sys::Win32::System::Memory::{VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, CreateRemoteThread, GetCurrentProcess, GetCurrentThread, OpenEventW, OpenProcess, QueryFullProcessImageNameW, ReleaseMutex,
    SetEvent, SetPriorityClass, SetThreadPriority, Sleep, SwitchToThread, WaitForSingleObject, HIGH_PRIORITY_CLASS, INFINITE, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, SYNCHRONIZATION_SYNCHRONIZE, THREAD_PRIORITY_HIGHEST,
};

/// Names of patch DLLs that mean a game is already patched.
const PATCH_MODULES: [&str; 2] = ["2026patch.dll", "ProotPatch2026.dll"];

/// The size of the arena given to the client's anti-tamper service (64 MiB).
const ARENA_SIZE: usize = 0x0400_0000;

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end]).to_string_lossy().into_owned()
}

/// Upper-cased for comparing Windows paths and module names.
fn fold(s: &str) -> String {
    s.to_uppercase()
}

/// Prints a line now (stdout is unbuffered in spirit: the console window is the user's only view).
macro_rules! say {
    ($($t:tt)*) => {{
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, $($t)*);
        let _ = out.flush();
    }};
}

/// A handle closed when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// The base address of module `name` in process `pid`, or 0.
fn module_base(pid: u32, name: &str) -> usize {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        if snapshot == INVALID_HANDLE_VALUE {
            return 0;
        }
        let _snapshot = Owned(snapshot);
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let want = fold(name);
        let mut more = Module32FirstW(snapshot, &mut entry) != 0;
        while more {
            if fold(&from_wide(&entry.szModule)) == want {
                return entry.modBaseAddr as usize;
            }
            more = Module32NextW(snapshot, &mut entry) != 0;
        }
        0
    }
}

/// This executable's folder.
fn own_folder() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

fn read<T: Copy + Default>(process: HANDLE, address: usize) -> Option<T> {
    let mut value = T::default();
    let mut count = 0usize;
    let ok = unsafe { ReadProcessMemory(process, address as *const c_void, &mut value as *mut T as *mut c_void, std::mem::size_of::<T>(), &mut count) };
    (ok != 0 && count == std::mem::size_of::<T>()).then_some(value)
}

fn write(process: HANDLE, address: usize, bytes: &[u8]) -> bool {
    let mut count = 0usize;
    let ok = unsafe { WriteProcessMemory(process, address as *const c_void, bytes.as_ptr() as *const c_void, bytes.len(), &mut count) };
    ok != 0 && count == bytes.len()
}

fn alive(process: HANDLE) -> bool {
    unsafe { WaitForSingleObject(process, 0) == WAIT_TIMEOUT }
}

fn now() -> u64 {
    unsafe { GetTickCount64() }
}

/// `--wait-ready [dir]`: succeeds once an injector watching `dir` (default: this folder) is ready.
fn wait_ready(root: Option<OsString>) -> i32 {
    let Some(root) = root.map(PathBuf::from).or_else(own_folder) else { return 2 };
    let name = wide(ready::ready_event_name(&root.to_string_lossy()));
    let deadline = now() + 30_000;
    while now() < deadline {
        unsafe {
            let event = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
            if !event.is_null() {
                let result = WaitForSingleObject(event, 100);
                CloseHandle(event);
                if result == WAIT_OBJECT_0 {
                    return 0;
                }
            }
            Sleep(20);
        }
    }
    say!("[-] The RektRoom patch didn't become ready. Check its window.");
    2
}

/// Finds this folder's unpatched `RecRoom.exe`, waiting for it to start.
fn wait_for_game(expected: &Path) -> (Owned, u32) {
    let expected = fold(&expected.to_string_lossy());
    loop {
        unsafe {
            let snapshot = Owned(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = snapshot.0 != INVALID_HANDLE_VALUE && Process32FirstW(snapshot.0, &mut entry) != 0;
            while more {
                if fold(&from_wide(&entry.szExeFile)) == "RECROOM.EXE" {
                    let pid = entry.th32ProcessID;
                    let access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION | PROCESS_CREATE_THREAD | SYNCHRONIZATION_SYNCHRONIZE;
                    let candidate = OpenProcess(access, 0, pid);
                    if !candidate.is_null() {
                        let candidate = Owned(candidate);
                        let mut path = [0u16; 32768];
                        let mut length = path.len() as u32;
                        let same_folder = QueryFullProcessImageNameW(candidate.0, 0, path.as_mut_ptr(), &mut length) != 0
                            && fold(&from_wide(&path[..length as usize])) == expected;
                        if same_folder && PATCH_MODULES.iter().all(|m| module_base(pid, m) == 0) {
                            return (candidate, pid);
                        }
                    }
                }
                more = Process32NextW(snapshot.0, &mut entry) != 0;
            }
            drop(snapshot);
            Sleep(1);
        }
    }
}

/// Waits for the anti-tamper service's arena slot in `Referee.dll` to be in use and gives it a local
/// arena if it has none. The client's service backend is retired, so without this the first
/// dereference of the slot crashes the game.
///
/// Runtime probe on 20260323.14: the caller at 0x217EC62 loads `[Referee+ARENA_SLOT]`, then its
/// pointee, and adds 0x100040 before faulting at `BOOTSTRAP_INSTRUCTION` (`mov eax,[r8]`).
fn prepare_client(process: HANDLE, pid: u32) -> bool {
    let deadline = now() + 10_000;
    let mut base = 0usize;
    while now() < deadline && alive(process) {
        if base == 0 {
            base = module_base(pid, "Referee.dll");
        }
        // Wait until the measured instruction and an initialised pointer slot are there, rather than
        // writing as soon as the module appears. An arena that's already set is kept.
        let ready = base != 0
            && read::<[u8; 3]>(process, base + referee::BOOTSTRAP_INSTRUCTION) == Some([0x41, 0x8B, 0x00])
            && read::<usize>(process, base + referee::ARENA_SLOT).is_some_and(|p| p != 0);
        if !ready {
            unsafe { SwitchToThread() };
            continue;
        }
        let pointer = read::<usize>(process, base + referee::ARENA_SLOT).unwrap_or_default();
        let Some(arena) = read::<usize>(process, pointer) else {
            unsafe { SwitchToThread() };
            continue;
        };
        if arena != 0 {
            return true;
        }
        let arena = unsafe { VirtualAllocEx(process, std::ptr::null(), ARENA_SIZE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        if arena == 0 {
            return false;
        }
        // Three channel descriptors at stride 0x1500030, each with two length-prefixed,
        // double-buffered queues. A zero length underflows (length - 0x1C) / 2 at Referee+0x698390,
        // so each queue gets a bounded local length. Nothing consumes them; full queues are handled
        // by the client as usual.
        for channel in 0..3usize {
            let segment = arena + channel * 0x150_0030;
            for (offset, length) in [(0xA0usize, 0x8_0000u32), (0x10_0040, 0x100_0000)] {
                let capacity = (length - 0x1C) / 2;
                let header: Vec<u8> = [length, 0, 0, capacity, 0, 0, capacity, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
                if !write(process, segment + offset, &header) {
                    return false;
                }
            }
        }
        return write(process, pointer, &arena.to_le_bytes());
    }
    false
}

/// Loads `dll` into the game with a remote `LoadLibraryW` and waits up to 5 s for it.
fn inject(process: HANDLE, pid: u32, dll: &Path) -> bool {
    let deadline = now() + 5_000;
    while module_base(pid, "GameAssembly.dll") == 0 && now() < deadline && alive(process) {
        unsafe { Sleep(10) };
    }
    let path = wide(dll);
    let size = path.len() * 2;
    unsafe {
        let remote_path = VirtualAllocEx(process, std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if remote_path.is_null() || !write(process, remote_path as usize, std::slice::from_raw_parts(path.as_ptr() as *const u8, size)) {
            return false;
        }
        // LoadLibraryW may be forwarded to another system module: find the module that really
        // owns it and relocate its offset into the game, rather than trusting our own address.
        let kernel32 = wide("kernel32.dll");
        let Some(loader) = GetProcAddress(GetModuleHandleW(kernel32.as_ptr()), c"LoadLibraryW".as_ptr() as *const u8) else { return false };
        let mut owner: HMODULE = std::ptr::null_mut();
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, loader as *const u16, &mut owner);
        let mut owner_path = [0u16; 260];
        GetModuleFileNameW(owner, owner_path.as_mut_ptr(), owner_path.len() as u32);
        let owner_path = from_wide(&owner_path);
        let owner_name = owner_path.rsplit('\\').next().unwrap_or(&owner_path);
        let remote_owner = module_base(pid, owner_name);
        if remote_owner == 0 {
            return false;
        }
        let remote_load = remote_owner + (loader as usize - owner as usize);
        let start: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(remote_load);
        let thread = CreateRemoteThread(process, std::ptr::null(), 0, Some(start), remote_path, 0, std::ptr::null_mut());
        if thread.is_null() {
            return false;
        }
        let thread = Owned(thread);
        if WaitForSingleObject(thread.0, 5000) != WAIT_OBJECT_0 {
            // The path stays allocated while the remote loader may still be reading it.
            return false;
        }
        let name = dll.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let loaded = module_base(pid, &name) != 0;
        VirtualFreeEx(process, remote_path, 0, MEM_RELEASE);
        // Loading only proves the DLL is in; it installs its hooks on its own thread and reports in
        // 2026patch.log.
        loaded
    }
}

pub fn run(args: Vec<OsString>) -> i32 {
    let arg = |i: usize| args.get(i).map(|a| a.to_string_lossy().into_owned());
    if (args.len() == 1 || args.len() == 2) && arg(0).as_deref() == Some("--wait-ready") {
        return wait_ready(args.get(1).cloned());
    }
    // Drop-in mode anchors the DLL and INI to this executable's folder. The check modes stop before
    // opening another process, so the launch scripts can fail safely.
    let drop_in = args.is_empty() || (args.len() == 1 && arg(0).as_deref() == Some("--check-install"));
    let check_only = (drop_in && args.len() == 1) || (args.len() == 3 && arg(2).as_deref() == Some("--check-config"));
    if !drop_in && (args.is_empty() || args.len() > 3 || (args.len() == 3 && !check_only)) {
        say!("Usage: Injector.exe [game-folder [patch-dll [--check-config]]]");
        return 2;
    }
    say!("RektRoom patch injector\n-----------------------");
    let title = wide("RektRoom patch");
    unsafe { SetConsoleTitleW(title.as_ptr()) };

    let (root, dll) = if drop_in {
        let Some(root) = own_folder() else {
            say!("[-] Injector path is too long.");
            return 2;
        };
        let dll = root.join("2026patch.dll");
        (root, Some(dll))
    } else {
        let root = PathBuf::from(&args[0]);
        let dll = match args.get(1) {
            Some(d) => match std::path::absolute(d) {
                Ok(p) => Some(p),
                Err(_) => {
                    say!("[-] Patch DLL path is invalid.");
                    return 2;
                }
            },
            None => None,
        };
        (root, dll)
    };
    if let Some(dll) = &dll {
        if !dll.exists() {
            say!("2026patch.dll is missing. Repair the game in the RektRoom launcher.");
            return 2;
        }
        let key_file = std::env::var_os(config::VOICE_KEY_FILE_VAR).map(PathBuf::from);
        if let Err(e) = config::load(&dll.with_file_name("2026patch.ini"), key_file.as_deref()) {
            say!("[-] {e}");
            return 2;
        }
    }
    if !fingerprint::supports_installation(&root) {
        say!("This patch needs Rec Room {}. Install it from Steam in the RektRoom launcher.", fingerprint::CLIENT_VERSION);
        return 2;
    }
    if check_only {
        say!("{} game and patch files verified.", fingerprint::CLIENT_VERSION);
        return 0;
    }
    if let Some(dll) = &dll {
        say!("[*] Patch DLL: {}", dll.display());
    }
    say!("[*] Waiting for RecRoom.exe. If launching manually, start the game now...");

    unsafe {
        // One attach at a time; never launch or close the player's game.
        let mutex_name = wide(ready::INJECTOR_MUTEX);
        let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return 3;
        }
        let mutex = Owned(mutex);
        let lock = WaitForSingleObject(mutex.0, INFINITE);
        if lock != WAIT_OBJECT_0 && lock != WAIT_ABANDONED {
            return 3;
        }
        // Ready means "watching for the game", signalled after the checks and the attach lock, so the
        // script starts the game only now and the arena slot is reached in time.
        let ready_name = wide(ready::ready_event_name(&root.to_string_lossy()));
        let ready = CreateEventW(std::ptr::null(), 1, 1, ready_name.as_ptr());
        if ready.is_null() {
            ReleaseMutex(mutex.0);
            return 3;
        }
        let ready = Owned(ready);
        SetEvent(ready.0);
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);

        let (process, pid) = wait_for_game(&root.join("RecRoom.exe"));
        say!("[+] Found the game, PID {pid}");
        say!("[*] Preparing the game for the patch...");
        let initialized = prepare_client(process.0, pid);
        let injected = match &dll {
            Some(dll) if initialized => {
                say!("[*] Loading the patch...");
                inject(process.0, pid, dll)
            }
            Some(_) => false,
            None => true,
        };
        let ok = initialized && injected;
        if ok {
            say!("[+] Done. The patch is loaded.");
        } else {
            say!("[-] Preparing the game or loading the patch failed. Start the game from the RektRoom launcher.");
        }
        drop(process);
        drop(ready);
        ReleaseMutex(mutex.0);
        drop(mutex);
        if ok {
            Sleep(1500);
        }
        if ok {
            0
        } else {
            1
        }
    }
}
