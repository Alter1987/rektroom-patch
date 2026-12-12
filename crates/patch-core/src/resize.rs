//! Screen-share frame scaling on the CPU (bilinear), for both ordinary 8-bit BGRA desktops and HDR
//! desktops that hand over linear scRGB half-floats. Output is always BGRX at the requested size.

use std::sync::OnceLock;

/// Scales a BGRA image (`pitch` bytes per row) to `width` x `height` BGRX in `pixels`, using
/// fixed-point bilinear sampling.
pub fn resize_bgra(source: &[u8], pitch: usize, source_width: usize, source_height: usize, width: usize, height: usize, pixels: &mut Vec<u8>) {
    pixels.resize(width * height * 4, 0);
    let columns: Vec<(usize, usize, i64)> = (0..width)
        .map(|x| {
            let position = (((2 * x + 1) * source_width * 128 / width) as i64 - 128).clamp(0, (source_width as i64 - 1) * 256);
            let left = (position / 256) as usize;
            (left * 4, (left + 1).min(source_width - 1) * 4, position % 256)
        })
        .collect();
    for y in 0..height {
        let position = (((2 * y + 1) * source_height * 128 / height) as i64 - 128).clamp(0, (source_height as i64 - 1) * 256);
        let top = (position / 256) as usize;
        let weight = position % 256;
        let first = &source[top * pitch..];
        let second = &source[(top + 1).min(source_height - 1) * pitch..];
        let row = &mut pixels[y * width * 4..(y + 1) * width * 4];
        for (x, &(left, right, cw)) in columns.iter().enumerate() {
            for c in 0..3 {
                let a = first[left + c] as i64 * (256 - cw) + first[right + c] as i64 * cw;
                let b = second[left + c] as i64 * (256 - cw) + second[right + c] as i64 * cw;
                row[x * 4 + c] = ((a * (256 - weight) + b * weight + 32768) >> 16) as u8;
            }
            row[x * 4 + 3] = 255;
        }
    }
}

/// Half-float bits to their value; NaN and negative infinity read as 0, positive infinity as the
/// largest half.
fn half_table() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0u32..65536)
            .map(|i| {
                let exponent = ((i >> 10) & 31) as i32;
                let mantissa = (i & 1023) as f32;
                if exponent == 31 {
                    if i & 0x8000 != 0 || mantissa != 0.0 {
                        0.0
                    } else {
                        65504.0
                    }
                } else {
                    let base = if exponent != 0 { 1.0 + mantissa / 1024.0 } else { mantissa / 1024.0 };
                    let value = base * 2f32.powi(if exponent != 0 { exponent - 15 } else { -14 });
                    if i & 0x8000 != 0 {
                        -value
                    } else {
                        value
                    }
                }
            })
            .collect()
    })
}

/// Linear 0..=1 (in 4096 steps) to 8-bit sRGB.
fn srgb_table() -> &'static [u8] {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=4096)
            .map(|i| {
                let x = i as f32 / 4096.0;
                let gamma = if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
                (gamma * 255.0 + 0.5) as u8
            })
            .collect()
    })
}

/// Scales an HDR desktop (linear scRGB, RGBA half-floats, `pitch` bytes per row) to `width` x
/// `height` BGRX sRGB, dividing by Windows' SDR white level (`white_scale` = 1000 / SDRWhiteLevel)
/// and clamping highlights.
pub fn resize_scrgb(source: &[u8], pitch: usize, source_width: usize, source_height: usize, width: usize, height: usize, white_scale: f32, pixels: &mut Vec<u8>) {
    let linear = half_table();
    let srgb = srgb_table();
    pixels.resize(width * height * 4, 0);
    let half = |row: &[u8], index: usize| linear[u16::from_le_bytes([row[index * 2], row[index * 2 + 1]]) as usize];
    let columns: Vec<(usize, usize, f32)> = (0..width)
        .map(|x| {
            let position = ((x as f32 + 0.5) * source_width as f32 / width as f32 - 0.5).clamp(0.0, (source_width - 1) as f32);
            let left = position as usize;
            (left * 4, (left + 1).min(source_width - 1) * 4, position - left as f32)
        })
        .collect();
    for y in 0..height {
        let position = ((y as f32 + 0.5) * source_height as f32 / height as f32 - 0.5).clamp(0.0, (source_height - 1) as f32);
        let top = position as usize;
        let weight = position - top as f32;
        let first = &source[top * pitch..];
        let second = &source[(top + 1).min(source_height - 1) * pitch..];
        let row = &mut pixels[y * width * 4..(y + 1) * width * 4];
        for (x, &(left, right, cw)) in columns.iter().enumerate() {
            for c in 0..3 {
                let a = half(first, left + c) * (1.0 - cw) + half(first, right + c) * cw;
                let b = half(second, left + c) * (1.0 - cw) + half(second, right + c) * cw;
                let value = ((a * (1.0 - weight) + b * weight) * white_scale).clamp(0.0, 1.0);
                row[x * 4 + 2 - c] = srgb[(value * 4096.0 + 0.5) as usize];
            }
            row[x * 4 + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_scaling() {
        // 2x1 source (black, white) with padding in the pitch, scaled to 4x2.
        let source = [0, 0, 0, 0, 255, 255, 255, 0, 9, 9];
        let mut out = Vec::new();
        resize_bgra(&source, 10, 2, 1, 4, 2, &mut out);
        assert_eq!(out.len(), 32);
        let row: Vec<u8> = out[..16].chunks(4).map(|p| p[0]).collect();
        assert_eq!(row, [0, 64, 191, 255]);
        assert_eq!(&out[..16], &out[16..], "a one-row source repeats");
        assert!(out.chunks(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]));
        // Same size is an exact copy.
        let mut same = Vec::new();
        resize_bgra(&[1, 2, 3, 4, 5, 6, 7, 8], 8, 2, 1, 2, 1, &mut same);
        assert_eq!(same, [1, 2, 3, 255, 5, 6, 7, 255]);
    }

    #[test]
    fn hdr_scaling() {
        let t = half_table();
        assert_eq!((t[0x3C00], t[0x0000], t[0x4000], t[0xBC00], t[0x7C00], t[0xFC00], t[0x7E00]), (1.0, 0.0, 2.0, -1.0, 65504.0, 0.0, 0.0));
        let s = srgb_table();
        assert_eq!((s[0], s[4096], s.len()), (0, 255, 4097));
        // One pixel: red 1.0, green 0.5 linear, blue 2.0 (clamped); RGBA in, BGRX out.
        let px: Vec<u8> = [0x3C00u16, 0x3800, 0x4000, 0x3C00].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut out = Vec::new();
        resize_scrgb(&px, 8, 1, 1, 1, 1, 1.0, &mut out);
        assert_eq!(out, [255, 188, 255, 255]);
        resize_scrgb(&px, 8, 1, 1, 1, 1, 0.5, &mut out);
        assert_eq!(out, [255, 137, 188, 255], "white level scales before clamping");
    }
}
