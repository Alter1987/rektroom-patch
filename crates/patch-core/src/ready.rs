//! The names the injector uses to tell the launch scripts it's watching for the game.

/// The event signalled once the injector for the game folder `root` is ready. FNV-1a over the
/// lower-cased path, so the same folder always gives the same name.
pub fn ready_event_name(root: &str) -> String {
    let mut hash: u64 = 14695981039346656037;
    for unit in root.encode_utf16() {
        let lowered = char::from_u32(unit as u32).and_then(|c| c.to_lowercase().next()).map_or(unit, |c| c as u32 as u16);
        hash ^= lowered as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("Local\\RektRoomPatchReady-{hash}")
}

/// The mutex that keeps two injectors from attaching at once.
pub const INJECTOR_MUTEX: &str = "Local\\RektRoomPatchInjector";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_folder_not_its_case() {
        assert_eq!(ready_event_name(r"C:\Games\RektRoom"), ready_event_name(r"c:\games\REKTROOM"));
        assert_ne!(ready_event_name(r"C:\Games\RektRoom"), ready_event_name(r"C:\Games\RektRoom2"));
        assert_eq!(ready_event_name(""), "Local\\RektRoomPatchReady-14695981039346656037");
    }
}
