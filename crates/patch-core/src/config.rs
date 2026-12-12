//! `2026patch.ini`: one `[config]` section, read once at startup by both the injector's check and
//! the DLL, so they always agree.

use crate::network::{lower, public_key, Network};
use std::path::Path;

/// The environment variable naming a file whose contents replace `VoiceKeyXml`, for testing a voice
/// server without editing the INI. Read by both the injector and the game, which inherits it.
pub const VOICE_KEY_FILE_VAR: &str = "REKTROOM_TACHYON_PUBLIC_KEY";

/// The longest value Windows' INI reader would return whole (4096 UTF-16 units).
const MAX_VALUE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub network: Network,
    /// The voice (Tachyon) server's public key, or empty to keep the client's.
    pub voice_key_xml: String,
    /// Screen-share target rate, 1-60, or 0 to keep the client's presets.
    pub frames_per_second: i32,
    /// Extra diagnostics in `2026patch.log`.
    pub verbose: bool,
    /// Skip the stored-device-ID migration that hangs launch and Create Account.
    pub suppress_duid_mismatch: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { network: Network::default(), voice_key_xml: String::new(), frames_per_second: 0, verbose: false, suppress_duid_mismatch: true }
    }
}

/// An INI file as Windows reads one: `[section]` headers and `key=value` lines, names compared
/// without case, values trimmed and unquoted, the first occurrence of a key winning. `;` and `#`
/// lines, and anything that isn't one of those shapes, are ignored.
#[derive(Debug, Default)]
pub struct Ini {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let mut ini = Ini::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.split_once(']')).map(|(n, _)| n.trim()) {
                ini.sections.push((name.to_ascii_lowercase(), Vec::new()));
            } else if let (Some((key, value)), Some((_, entries))) = (line.split_once('='), ini.sections.last_mut()) {
                let value = value.trim();
                let value = match value.as_bytes() {
                    [q @ (b'"' | b'\''), .., last] if last == q && value.len() >= 2 => &value[1..value.len() - 1],
                    _ => value,
                };
                entries.push((key.trim().to_ascii_lowercase(), value.to_owned()));
            }
        }
        ini
    }

    /// The value of `key` in `section`, if present.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        let (section, key) = (section.to_ascii_lowercase(), key.to_ascii_lowercase());
        self.sections
            .iter()
            .filter(|(name, _)| *name == section)
            .flat_map(|(_, entries)| entries)
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Whether `section` exists and has at least one entry.
    pub fn has_entries(&self, section: &str) -> bool {
        let section = section.to_ascii_lowercase();
        self.sections.iter().any(|(name, entries)| *name == section && !entries.is_empty())
    }
}

/// Decodes an INI file: UTF-16LE with a byte-order mark, otherwise UTF-8 (with or without one).
pub fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        if rest.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16(&units).ok();
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

const TOO_LONG: &str = "A configuration setting is too long or contains invalid text.";

fn value(ini: &Ini, name: &str) -> Result<String, String> {
    let v = ini.get("config", name).unwrap_or_default();
    if v.encode_utf16().count() > MAX_VALUE {
        return Err(TOO_LONG.into());
    }
    Ok(v.to_owned())
}

/// `true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`; absent or blank keeps `default`.
fn flag(ini: &Ini, name: &str, default: bool) -> Option<bool> {
    match lower(ini.get("config", name).unwrap_or_default()).as_str() {
        "" => Some(default),
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Loads and checks the settings in `path`. `voice_key_file` is the value of
/// [`VOICE_KEY_FILE_VAR`], if set. Every supplied value is checked before any hook is installed,
/// so a mistyped address never quietly mixes with the client's own.
pub fn load(path: &Path, voice_key_file: Option<&Path>) -> Result<Settings, String> {
    let bytes = std::fs::read(path).map_err(|_| "2026patch.ini is missing. Place it beside 2026patch.dll.".to_owned())?;
    let text = decode(&bytes).ok_or(TOO_LONG)?;
    parse(&text, voice_key_file)
}

/// [`load`], from the file's text.
pub fn parse(text: &str, voice_key_file: Option<&Path>) -> Result<Settings, String> {
    let ini = Ini::parse(text);
    // An INI in the earliest 2026 layout would parse and apply nothing, which looks exactly like an
    // unconfigured install, so it's refused.
    if ["Network", "ScreenShare", "Logging"].iter().any(|s| ini.has_entries(s)) {
        return Err("2026patch.ini uses the previous section layout. Move every setting under [config]; ServerUrl is now ApiHost and Verbose is now EnableTracing.".into());
    }
    let mut settings = Settings::default();
    settings.network.api_host = value(&ini, "ApiHost")?;
    settings.network.server_domain = lower(&value(&ini, "ServerDomain")?);
    settings.network.cached_server_domain = lower(&value(&ini, "CachedServerDomain")?);
    settings.voice_key_xml = value(&ini, "VoiceKeyXml")?;
    if !settings.network.valid() {
        return Err("When supplied, ApiHost must be a host name or HTTP(S) origin and ServerDomain a valid service domain covering it.".into());
    }
    let flags = (
        flag(&ini, "DisableCertificatePinning", false),
        flag(&ini, "AllowUnsignedImages", false),
        flag(&ini, "EnableTracing", false),
        flag(&ini, "SuppressDuidMismatch", true),
    );
    let (Some(pinning), Some(unsigned), Some(verbose), Some(duid)) = flags else {
        return Err("DisableCertificatePinning, AllowUnsignedImages, EnableTracing and SuppressDuidMismatch must be true or false.".into());
    };
    settings.network.disable_certificate_pinning = pinning;
    settings.network.allow_unsigned_images = unsigned;
    settings.verbose = verbose;
    settings.suppress_duid_mismatch = duid;
    let fps = ini.get("config", "FramesPerSecond").unwrap_or_default();
    settings.frames_per_second = if fps.is_empty() { 0 } else { fps.parse().unwrap_or(-1) };
    if !(0..=60).contains(&settings.frames_per_second) {
        return Err("FramesPerSecond must be between 0 and 60 (0 retains the client presets).".into());
    }
    if let Some(file) = voice_key_file {
        let key = std::fs::read(file).map_err(|_| "Cannot open the Tachyon public key file.".to_owned())?;
        let key = &key[..key.len().min(MAX_VALUE + 1)];
        if key.is_empty() {
            return Err("The public key file is empty.".into());
        }
        settings.voice_key_xml = String::from_utf8_lossy(key).into_owned();
    }
    // Private RSA material belongs on the voice server and is refused here.
    if !settings.voice_key_xml.is_empty() && !public_key(&settings.voice_key_xml) {
        return Err("VoiceKeyXml must contain only public RSA Modulus and Exponent fields.".into());
    }
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "<RSAKeyValue><Modulus>dGVzdA==</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>";

    #[test]
    fn the_shipped_ini_loads_with_its_defaults() {
        let s = parse(include_str!("../../../dist/2026patch.ini"), None).unwrap();
        assert_eq!(s.network.api_host, "https://ns.rektroom.dev");
        assert_eq!(s.network.server_domain, "rektroom.dev");
        assert!(s.network.disable_certificate_pinning && s.network.allow_unsigned_images && s.suppress_duid_mismatch);
        assert!(!s.verbose && s.frames_per_second == 0 && s.voice_key_xml.is_empty());
    }

    #[test]
    fn values_and_flags() {
        let s = parse(
            &format!("; note\r\n[Config]\r\napihost = ns.rektroom.dev:8443\r\nServerDomain=RektRoom.DEV\r\nEnableTracing=on\r\nSuppressDuidMismatch=0\r\nFramesPerSecond=30\r\nVoiceKeyXml=\"{KEY}\"\r\nApiHost=ignored.dev\r\n"),
            None,
        )
        .unwrap();
        assert_eq!((s.network.api_host.as_str(), s.network.server_domain.as_str()), ("ns.rektroom.dev:8443", "rektroom.dev"));
        assert!(s.verbose && !s.suppress_duid_mismatch && !s.network.disable_certificate_pinning);
        assert_eq!((s.frames_per_second, s.voice_key_xml.as_str()), (30, KEY));
        assert_eq!(parse("", None).unwrap(), Settings::default(), "a blank file keeps everything native");
    }

    #[test]
    fn bad_values_are_refused() {
        for (ini, start) in [
            ("[Network]\nServerUrl=x\n", "2026patch.ini uses the previous"),
            ("[config]\nApiHost=ns.other.dev\nServerDomain=rektroom.dev\n", "When supplied"),
            ("[config]\nEnableTracing=maybe\n", "DisableCertificatePinning"),
            ("[config]\nFramesPerSecond=61\n", "FramesPerSecond"),
            ("[config]\nFramesPerSecond=-1\n", "FramesPerSecond"),
            ("[config]\nFramesPerSecond=ten\n", "FramesPerSecond"),
            ("[config]\nVoiceKeyXml=<RSAKeyValue><D>AQAB</D></RSAKeyValue>\n", "VoiceKeyXml"),
        ] {
            let err = parse(ini, None).unwrap_err();
            assert!(err.starts_with(start), "{ini:?}: {err}");
        }
        let long = format!("[config]\nVoiceKeyXml={}\n", "A".repeat(MAX_VALUE + 1));
        assert_eq!(parse(&long, None).unwrap_err(), TOO_LONG);
        assert!(parse("[Network]\n", None).is_ok(), "an empty old section is harmless");
    }

    #[test]
    fn files_and_the_key_override() {
        let dir = std::env::temp_dir().join(format!("rektroom-patch-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("2026patch.ini");
        assert!(load(&ini, None).unwrap_err().starts_with("2026patch.ini is missing"));
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("[config]\r\nServerDomain=rektroom.dev\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(&ini, utf16).unwrap();
        assert_eq!(load(&ini, None).unwrap().network.server_domain, "rektroom.dev");
        let key = dir.join("pub.xml");
        std::fs::write(&key, KEY).unwrap();
        assert_eq!(load(&ini, Some(&key)).unwrap().voice_key_xml, KEY);
        std::fs::write(&key, "").unwrap();
        assert_eq!(load(&ini, Some(&key)).unwrap_err(), "The public key file is empty.");
        assert_eq!(load(&ini, Some(&dir.join("none.xml"))).unwrap_err(), "Cannot open the Tachyon public key file.");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
