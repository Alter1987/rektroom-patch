//! The one game client this patch supports. Every address the DLL uses belongs to this exact build,
//! so three modules must match byte for byte before anything is hooked; one changed file and the
//! patch does nothing.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// The supported client's version, as players and the README name it.
pub const CLIENT_VERSION: &str = "20260323.14";

/// Module name and SHA-256 (upper-case hex) of each fingerprinted module.
pub const SUPPORTED_MODULES: [(&str, &str); 3] = [
    ("GameAssembly.dll", "A6D90770CDFDA4043EADB278A16198ED0907C3BA2AC09BC37D06CD4DD22A1D84"),
    ("Referee.dll", "5868C90A7C67757F3B678AA356CBD933D646C9749E0ACAA31B7DCC9EAEE12EAD"),
    ("UnityPlayer.dll", "30F4A99C49566B2C5045469B5A39572DD2298ADC31F7FE2BC39D8BB8FC9D75BB"),
];

/// The SHA-256 of the file at `path`, as upper-case hex.
pub fn sha256_file(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 65536];
    loop {
        match file.read(&mut buffer).ok()? {
            0 => break,
            n => hash.update(&buffer[..n]),
        }
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02X}")).collect())
}

/// Whether the file at `path` has the `expected` hash.
pub fn matches_path(path: &Path, expected: &str) -> bool {
    sha256_file(path).is_some_and(|actual| actual == expected)
}

/// Whether the game folder `root` holds exactly the supported client's modules. Reads the files
/// only; nothing is loaded.
pub fn supports_installation(root: &Path) -> bool {
    SUPPORTED_MODULES.iter().all(|(name, hash)| matches_path(&root.join(name), hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_files() {
        let dir = std::env::temp_dir().join(format!("rektroom-patch-fp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("abc.bin");
        std::fs::write(&file, "abc").unwrap();
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert_eq!(sha256_file(&file).as_deref(), Some(abc));
        assert!(matches_path(&file, abc) && !matches_path(&file, &abc.to_lowercase()));
        assert!(!matches_path(&dir.join("missing"), abc));
        for (name, _) in SUPPORTED_MODULES {
            std::fs::write(dir.join(name), "not the real client").unwrap();
        }
        assert!(!supports_installation(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
