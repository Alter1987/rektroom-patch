//! The parts of RektRoom's game patch that don't touch the game: settings (`2026patch.ini`),
//! address rewriting, the voice-key check, the supported-client fingerprints, and the small
//! data structures the hooks share. Ported from `recflare/patch-2026` (MIT, dukedotdev).
//!
//! Everything here is plain Rust and tested on its own; the DLL and injector use it.

pub mod config;
pub mod fingerprint;
pub mod methods;
pub mod network;
pub mod offsets;
pub mod presence;
pub mod ready;
pub mod resize;
pub mod schedule;
pub mod wire;
