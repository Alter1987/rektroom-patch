//! DXGI desktop duplication is the fast capture path (and the only one that handles HDR scRGB
//! monitors, which [`patch_core::resize::resize_scrgb`] is ready for). It isn't ported yet, so
//! [`Duplication::capture`] always declines and [`super`] falls back to GDI `StretchBlt`, which
//! captures every monitor correctly, just more slowly. Porting it means driving `IDXGIOutput1`,
//! `ID3D11Device` and a staging texture through their COM vtables.

use super::Bounds;

#[derive(Default)]
pub struct Duplication;

impl Duplication {
    pub fn new() -> Self {
        Duplication
    }

    /// Always false for now: capture falls back to GDI.
    pub fn capture(&mut self, _bounds: Bounds, _width: i32, _height: i32, _pixels: &mut Vec<u8>) -> bool {
        false
    }
}
