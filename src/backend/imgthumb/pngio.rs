// Zero-dependency dlopen wrapper for libpng16.so.16 simplified read and fast PNG write APIs.
use super::{checked_pixel_len, dims_allowed, load_sym, open_lib, DecodedImage};
use std::ffi::{c_void, CStr};
use std::os::raw::c_int;

pub(crate) const SONAME: &CStr = c"libpng16.so.16";

const PNG_IMAGE_VERSION: u32 = 1;
const PNG_FORMAT_FLAG_ALPHA: u32 = 0x01;
const PNG_FORMAT_RGB: u32 = 0x02;
const PNG_FORMAT_RGBA: u32 = 0x03;
const PNG_IMAGE_FLAG_FAST: u32 = 0x02;
const PNG_IMAGE_ERROR_MASK: u32 = 0x03;
const PNG_IMAGE_WARNING: u32 = 1;
const PNG_MESSAGE_BYTES: usize = 64;
const PNG_ENCODE_SLACK_DIVISOR: usize = 8;
const PNG_ENCODE_BASE_OVERHEAD: usize = 4096;
pub(crate) const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const MAX_OUT_PNG_BYTES: usize = 8 * 1024 * 1024;

// Matches struct png_image in libpng 1.6 (version 1, frozen ABI since 1.6.0).
#[repr(C)]
struct PngImage {
    opaque: *mut c_void,
    version: u32,
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
    colormap_entries: u32,
    warning_or_error: u32,
    message: [u8; PNG_MESSAGE_BYTES],
}

impl PngImage {
    fn new() -> Self {
        Self {
            opaque: std::ptr::null_mut(),
            version: PNG_IMAGE_VERSION,
            width: 0,
            height: 0,
            format: 0,
            flags: 0,
            colormap_entries: 0,
            warning_or_error: 0,
            message: [0u8; PNG_MESSAGE_BYTES],
        }
    }

    fn failed(&self) -> bool {
        (self.warning_or_error & PNG_IMAGE_ERROR_MASK) > PNG_IMAGE_WARNING
    }
}

type BeginReadMem = unsafe extern "C" fn(*mut PngImage, *const c_void, usize) -> c_int;
type FinishRead =
    unsafe extern "C" fn(*mut PngImage, *const c_void, *mut c_void, i32, *mut c_void) -> c_int;
type ImageFree = unsafe extern "C" fn(*mut PngImage);
type WriteMem = unsafe extern "C" fn(
    *mut PngImage,
    *mut c_void,
    *mut usize,
    c_int,
    *const c_void,
    i32,
    *const c_void,
) -> c_int;

struct ImageGuard<'a> {
    image: PngImage,
    free: ImageFree,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl Drop for ImageGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: self.image was initialized for libpng and free is valid for the process lifetime.
        unsafe { (self.free)(&mut self.image) };
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PngLib {
    begin_read: BeginReadMem,
    finish_read: FinishRead,
    free: ImageFree,
    write_mem: WriteMem,
}

impl PngLib {
    pub(crate) fn load(soname: &CStr) -> Option<Self> {
        let lib = open_lib(soname)?;
        let begin_read_p = load_sym(lib, c"png_image_begin_read_from_memory")?;
        let finish_read_p = load_sym(lib, c"png_image_finish_read")?;
        let free_p = load_sym(lib, c"png_image_free")?;
        let write_mem_p = load_sym(lib, c"png_image_write_to_memory")?;
        // SAFETY: each symbol came from libpng16.so.16 and matches the C prototypes in png.h.
        unsafe {
            Some(Self {
                begin_read: std::mem::transmute::<*mut c_void, BeginReadMem>(begin_read_p),
                finish_read: std::mem::transmute::<*mut c_void, FinishRead>(finish_read_p),
                free: std::mem::transmute::<*mut c_void, ImageFree>(free_p),
                write_mem: std::mem::transmute::<*mut c_void, WriteMem>(write_mem_p),
            })
        }
    }

    /// Decodes a PNG from memory into 8-bit RGB or RGBA, enforcing strict dimension and pixel caps before allocation.
    pub(crate) fn decode(&self, bytes: &[u8]) -> Option<DecodedImage> {
        if bytes.len() < PNG_SIG.len() || !bytes.starts_with(&PNG_SIG) {
            return None;
        }
        let mut guard = ImageGuard {
            image: PngImage::new(),
            free: self.free,
            _marker: std::marker::PhantomData,
        };
        // SAFETY: guard.image is initialized with opaque=NULL and version=1; bytes is valid for bytes.len().
        let ok = unsafe {
            (self.begin_read)(
                &mut guard.image,
                bytes.as_ptr().cast::<c_void>(),
                bytes.len(),
            )
        };
        if ok == 0 || guard.image.failed() {
            return None;
        }
        let (w, h) = (guard.image.width, guard.image.height);
        if !dims_allowed(w, h) {
            return None;
        }
        let has_alpha = (guard.image.format & PNG_FORMAT_FLAG_ALPHA) != 0;
        let channels = if has_alpha { 4 } else { 3 };
        guard.image.format = if has_alpha {
            PNG_FORMAT_RGBA
        } else {
            PNG_FORMAT_RGB
        };
        let buf_len = checked_pixel_len(w, h, channels)?;
        let stride = i32::try_from((w as usize).checked_mul(channels)?).ok()?;
        let mut pixels = vec![0u8; buf_len];
        // SAFETY: pixels holds exactly h * stride bytes matching guard.image.format and dimensions.
        let done = unsafe {
            (self.finish_read)(
                &mut guard.image,
                std::ptr::null(),
                pixels.as_mut_ptr().cast::<c_void>(),
                stride,
                std::ptr::null_mut(),
            )
        };
        if done == 0 || guard.image.failed() {
            return None;
        }
        Some(DecodedImage {
            pixels,
            width: w,
            height: h,
            source_width: w,
            source_height: h,
            channels,
        })
    }

    /// Encodes 8-bit RGB or RGBA pixels to a valid PNG using libpng fast compression.
    pub(crate) fn encode(&self, pixels: &[u8], w: u32, h: u32, channels: usize) -> Option<Vec<u8>> {
        if w == 0 || h == 0 || (channels != 3 && channels != 4) {
            return None;
        }
        let expected = checked_pixel_len(w, h, channels)?;
        if pixels.len() < expected {
            return None;
        }
        let stride = i32::try_from((w as usize).checked_mul(channels)?).ok()?;
        let format = if channels == 4 {
            PNG_FORMAT_RGBA
        } else {
            PNG_FORMAT_RGB
        };
        let mut cap = expected
            .saturating_add(expected / PNG_ENCODE_SLACK_DIVISOR)
            .saturating_add(PNG_ENCODE_BASE_OVERHEAD)
            .min(MAX_OUT_PNG_BYTES);
        let mut out = vec![0u8; cap];
        for attempt in 0..2 {
            let mut img = PngImage::new();
            img.width = w;
            img.height = h;
            img.format = format;
            img.flags = PNG_IMAGE_FLAG_FAST;
            let mut written = out.len();
            // SAFETY: out has length written, pixels has expected bytes matching w x h x channels.
            let ok = unsafe {
                (self.write_mem)(
                    &mut img,
                    out.as_mut_ptr().cast::<c_void>(),
                    &mut written,
                    0,
                    pixels.as_ptr().cast::<c_void>(),
                    stride,
                    std::ptr::null(),
                )
            };
            if ok != 0 && !img.failed() && written <= out.len() && written > 0 {
                out.truncate(written);
                return Some(out);
            }
            if attempt == 0 && written > out.len() && written <= MAX_OUT_PNG_BYTES {
                cap = written;
                out.resize(cap, 0);
                continue;
            }
            return None;
        }
        None
    }
}
