//! Screen capture for the screen-share feature. The client ships an unsupported-platform stub, so
//! the patch captures the chosen monitor itself: DXGI desktop duplication where it works (SDR and
//! HDR), GDI `StretchBlt` as a fallback, then a GDI+ JPEG. The pixel scaling lives in
//! [`patch_core::resize`]. A separate D3D device is used; the game's own context is never touched.

mod duplication;

use crate::log::{log, vlog};
use duplication::Duplication;
use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::core::GUID;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject, SetBrushOrgEx, SetStretchBltMode,
    StretchBlt, BITMAPINFO, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, HDC, SRCCOPY,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDisposeImage, GdipGetImageEncoders, GdipGetImageEncodersSize, GdipSaveImageToStream, GdiplusStartup, EncoderParameters,
    GdiplusStartupInput, GpBitmap, ImageCodecInfo,
};
use windows_sys::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;

/// A monitor's desktop rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Which backend produced a frame and how long it took (for the log).
#[derive(Clone, Copy, Default, Debug)]
pub struct Timing {
    pub duplication: bool,
}

/// GDI+ 32-bit RGB pixel format (id 9, 32 bpp); not exported by windows-sys.
const PIXEL_FORMAT_32BPP_RGB: i32 = 0x22009;

/// GUID of the quality `EncoderParameter`.
const ENCODER_QUALITY: GUID = GUID { data1: 0x1d5be4b5, data2: 0xfa4a, data3: 0x452d, data4: [0x9c, 0xdd, 0x5d, 0xb3, 0x51, 0x05, 0xe7, 0xeb] };

/// The JPEG encoder's CLSID, found once.
fn jpeg_encoder() -> Option<GUID> {
    static CODEC: OnceLock<Option<GUID>> = OnceLock::new();
    *CODEC.get_or_init(|| unsafe {
        let (mut count, mut size) = (0u32, 0u32);
        if GdipGetImageEncodersSize(&mut count, &mut size) != 0 || size == 0 {
            return None;
        }
        let mut storage = vec![0u8; size as usize];
        if GdipGetImageEncoders(count, size, storage.as_mut_ptr() as *mut ImageCodecInfo) != 0 {
            return None;
        }
        let encoders = std::slice::from_raw_parts(storage.as_ptr() as *const ImageCodecInfo, count as usize);
        encoders.iter().find(|e| wide_eq(e.MimeType, "image/jpeg")).map(|e| e.Clsid)
    })
}

/// Whether a null-terminated wide string equals `ascii`.
unsafe fn wide_eq(ptr: *const u16, ascii: &str) -> bool {
    let mut chars = Vec::new();
    let mut p = ptr;
    while !p.is_null() && *p != 0 {
        chars.push(*p);
        p = p.add(1);
    }
    chars.iter().copied().eq(ascii.encode_utf16())
}

/// Starts GDI+. Called once before the first capture.
pub fn start_gdiplus() -> bool {
    static TOKEN: OnceLock<usize> = OnceLock::new();
    *TOKEN.get_or_init(|| unsafe {
        let mut token = 0usize;
        let input = GdiplusStartupInput { GdiplusVersion: 1, DebugEventCallback: 0, SuppressBackgroundThread: 0, SuppressExternalCodecs: 0 };
        if GdiplusStartup(&mut token, &input, std::ptr::null_mut()) == 0 {
            token
        } else {
            log!("[DesktopCapture] Windows encoder initialization failed");
            0
        }
    }) != 0
}

/// Encodes `width` x `height` BGRX `pixels` as a JPEG at `quality` (0-100), at most 4 MiB.
fn encode_image(pixels: &[u8], width: i32, height: i32, quality: i32) -> Option<Vec<u8>> {
    let codec = jpeg_encoder()?;
    unsafe {
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        if GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_32BPP_RGB, pixels.as_ptr(), &mut bitmap) != 0 || bitmap.is_null() {
            return None;
        }
        let mut stream: *mut c_void = std::ptr::null_mut();
        if CreateStreamOnHGlobal(std::ptr::null_mut(), 1, &mut stream) < 0 || stream.is_null() {
            GdipDisposeImage(bitmap as *mut _);
            return None;
        }
        let level = quality.clamp(0, 100) as u32;
        // EncoderParameters with one Long quality value.
        #[repr(C)]
        struct Params {
            count: u32,
            guid: GUID,
            number_of_values: u32,
            kind: u32,
            value: *const c_void,
        }
        let params = Params { count: 1, guid: ENCODER_QUALITY, number_of_values: 1, kind: 4 /* ValueTypeLong */, value: &level as *const u32 as *const c_void };
        let saved = GdipSaveImageToStream(bitmap as *mut _, stream, &codec, &params as *const Params as *const EncoderParameters);
        let jpeg = if saved == 0 { read_stream(stream) } else { None };
        let vtbl = *(stream as *const *const IStreamVtbl);
        ((*vtbl).release)(stream);
        GdipDisposeImage(bitmap as *mut _);
        jpeg
    }
}

/// The two `IStream` vtable slots the encoder path needs (Read lives behind ISequentialStream).
#[repr(C)]
struct IStreamVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    read: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut u32) -> i32,
    write: usize,
    seek: unsafe extern "system" fn(*mut c_void, i64, u32, *mut u64) -> i32,
    set_size: usize,
    copy_to: usize,
    commit: usize,
    revert: usize,
    lock_region: usize,
    unlock_region: usize,
    stat: unsafe extern "system" fn(*mut c_void, *mut StatStg, u32) -> i32,
}

#[repr(C)]
struct StatStg {
    name: *mut u16,
    kind: u32,
    size: u64,
    rest: [u8; 48],
}

/// Reads a stream the encoder wrote into a byte vector (bounded at 4 MiB).
unsafe fn read_stream(stream: *mut c_void) -> Option<Vec<u8>> {
    let vtbl = *(stream as *const *const IStreamVtbl);
    let mut stat: StatStg = std::mem::zeroed();
    if ((*vtbl).stat)(stream, &mut stat, 1 /* STATFLAG_NONAME */) < 0 || stat.size == 0 || stat.size > 4 * 1024 * 1024 {
        return None;
    }
    if ((*vtbl).seek)(stream, 0, 0 /* STREAM_SEEK_SET */, std::ptr::null_mut()) < 0 {
        return None;
    }
    let mut jpeg = vec![0u8; stat.size as usize];
    let mut read = 0u32;
    if ((*vtbl).read)(stream, jpeg.as_mut_ptr() as *mut c_void, jpeg.len() as u32, &mut read) < 0 || read as usize != jpeg.len() {
        return None;
    }
    Some(jpeg)
}

/// The capture backends, kept for the lifetime of the process (capture tasks are serialised by the
/// client). The D3D resources must not be torn down from DLL detach under the loader lock.
struct State {
    duplication: Duplication,
    pixels: Vec<u8>,
}

fn state() -> &'static mut State {
    static STATE: OnceLock<usize> = OnceLock::new();
    let ptr = *STATE.get_or_init(|| Box::into_raw(Box::new(State { duplication: Duplication::new(), pixels: Vec::new() })) as usize);
    unsafe { &mut *(ptr as *mut State) }
}

/// Captures `bounds` and encodes it as a JPEG scaled to `width` (height follows the aspect ratio) at
/// `quality`. Tries DXGI duplication, then GDI. Returns the JPEG and which backend was used.
pub fn encode(bounds: Bounds, width: i32, quality: i32) -> Option<(Vec<u8>, Timing)> {
    if bounds.width <= 0 || bounds.height <= 0 || bounds.width > 32768 || bounds.height > 32768 || width <= 0 || width > 4096 {
        return None;
    }
    let height = (width as i64 * bounds.height as i64 / bounds.width as i64) as i32;
    if height <= 0 || height > 4096 {
        return None;
    }
    let st = state();
    if st.duplication.capture(bounds, width, height, &mut st.pixels) {
        let jpeg = encode_image(&st.pixels, width, height, quality)?;
        return Some((jpeg, Timing { duplication: true }));
    }
    let jpeg = capture_gdi(bounds, width, height, quality)?;
    Some((jpeg, Timing { duplication: false }))
}

/// The GDI fallback: `StretchBlt` the monitor into a top-down DIB, then encode it.
fn capture_gdi(bounds: Bounds, width: i32, height: i32, quality: i32) -> Option<Vec<u8>> {
    unsafe {
        let desktop = GetDC(std::ptr::null_mut());
        if desktop.is_null() {
            return None;
        }
        let result = gdi_blit(desktop, bounds, width, height, quality);
        ReleaseDC(std::ptr::null_mut(), desktop);
        result
    }
}

unsafe fn gdi_blit(desktop: HDC, bounds: Bounds, width: i32, height: i32, quality: i32) -> Option<Vec<u8>> {
    let destination = CreateCompatibleDC(desktop);
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    info.bmiHeader.biHeight = -height; // top-down, matching the encoder's stride
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB as u32;
    let mut pixels: *mut c_void = std::ptr::null_mut();
    let bitmap = CreateDIBSection(desktop, &info, DIB_RGB_COLORS, &mut pixels, std::ptr::null_mut(), 0);
    let mut jpeg = None;
    if !destination.is_null() && !bitmap.is_null() && !pixels.is_null() {
        let previous = SelectObject(destination, bitmap as *mut c_void);
        SetStretchBltMode(destination, HALFTONE);
        SetBrushOrgEx(destination, 0, 0, std::ptr::null_mut());
        let ok = StretchBlt(destination, 0, 0, width, height, desktop, bounds.x, bounds.y, bounds.width, bounds.height, SRCCOPY | CAPTUREBLT) != 0;
        if ok {
            GdiFlush();
            let bytes = std::slice::from_raw_parts(pixels as *const u8, (width * height * 4) as usize);
            jpeg = encode_image(bytes, width, height, quality);
        }
        SelectObject(destination, previous);
    }
    if !bitmap.is_null() {
        DeleteObject(bitmap as *mut c_void);
    }
    if !destination.is_null() {
        DeleteDC(destination);
    }
    jpeg
}

/// Silences unused-import warnings for the GDI symbols only some paths use.
#[allow(dead_code)]
fn _keep(_: unsafe extern "system" fn() -> i32) {
    let _ = BitBlt;
}

/// Logs the backend the first time it's used or when it changes.
pub fn log_backend(timing: Timing, jpeg_len: usize) {
    use std::sync::atomic::{AtomicI8, Ordering};
    static LAST: AtomicI8 = AtomicI8::new(-1);
    let backend = timing.duplication as i8;
    if LAST.swap(backend, Ordering::Relaxed) != backend {
        log!("[DesktopCapture] backend={} JPEG={jpeg_len}", if timing.duplication { "DXGI" } else { "GDI" });
    } else {
        vlog!("[DesktopCapture] frame backend={} JPEG={jpeg_len}", if timing.duplication { "DXGI" } else { "GDI" });
    }
}
