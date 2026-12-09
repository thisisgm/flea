//! A JPEG's first picture through libjpeg-turbo, decoded at a reduced DCT scale and then reduced to the drawn size.
use crate::g2::media_preview::helper::dl::{symbols, Library};
use flea::ui_logic_preview_core::pixels::MAX_SOURCE_PIXELS;
use gpui::RenderImage;
use image::{metadata::Orientation, ImageDecoder};
use std::ffi::{c_int, c_void};
use std::io::Cursor;
use std::sync::{Arc, OnceLock};

/// The TurboJPEG 3 soname libjpeg-turbo ships; without it a JPEG takes the image crate's decoder.
pub const LIBTURBOJPEG: &str = "libturbojpeg.so.0";

// tj3Init's TJINIT_DECOMPRESS, tj3Get's TJPARAM_JPEGWIDTH and TJPARAM_JPEGHEIGHT, and TJPF_RGB, from turbojpeg.h.
const INIT_DECOMPRESS: c_int = 1;
const PARAM_WIDTH: c_int = 5;
const PARAM_HEIGHT: c_int = 6;
const PIXEL_RGB: c_int = 0;
// The DCT scales libjpeg-turbo decodes at below full size, smallest first.
const EIGHTHS: [(c_int, c_int); 8] = [
    (1, 8),
    (1, 4),
    (3, 8),
    (1, 2),
    (5, 8),
    (3, 4),
    (7, 8),
    (1, 1),
];
// One eighth above the smallest scale that covers the drawn size: measured sharper than GdkPixbuf's first picture at card size.
const STEP_ABOVE: usize = 1;

// tjscalingfactor, passed by value.
#[repr(C)]
#[derive(Clone, Copy)]
struct Scaling {
    num: c_int,
    denom: c_int,
}

type Init = unsafe extern "C" fn(c_int) -> *mut c_void;
type Header = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> c_int;
type Get = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type SetScaling = unsafe extern "C" fn(*mut c_void, Scaling) -> c_int;
type Decompress =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut u8, c_int, c_int) -> c_int;
type Destroy = unsafe extern "C" fn(*mut c_void);

#[derive(Clone, Copy)]
struct Turbo {
    init: Init,
    header: Header,
    get: Get,
    scale: SetScaling,
    decompress: Decompress,
    destroy: Destroy,
}

fn turbo() -> Result<Turbo, String> {
    static OPENED: OnceLock<Result<Turbo, String>> = OnceLock::new();
    OPENED
        .get_or_init(|| {
            let library = Library::open(LIBTURBOJPEG)?;
            let turbo = symbols!(
                library,
                Turbo {
                    init: Init = "tj3Init",
                    header: Header = "tj3DecompressHeader",
                    get: Get = "tj3Get",
                    scale: SetScaling = "tj3SetScalingFactor",
                    decompress: Decompress = "tj3Decompress8",
                    destroy: Destroy = "tj3Destroy",
                }
            );
            // corner: a Library is never closed, so libturbojpeg stays loaded for the worker's life and every child inherits it.
            Ok(turbo)
        })
        .clone()
}

/// Loads the library before the worker answers READY, so no child pays for the load.
pub fn warm() -> bool {
    turbo().is_ok()
}

struct Handle(*mut c_void, Destroy);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from tj3Init and is destroyed once.
        unsafe { (self.1)(self.0) }
    }
}

/// The first picture of `bytes` at `target`, upright; a source smaller than the target keeps its own size.
pub fn first(bytes: &[u8], target: (u32, u32)) -> Result<Arc<RenderImage>, String> {
    let turbo = turbo()?;
    let orientation = image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes))
        .and_then(|mut decoder| decoder.orientation())
        .unwrap_or(Orientation::NoTransforms);
    // The decode runs in stored orientation, so a quarter turn asks for the target's sides swapped.
    let stored = match orientation.to_exif() {
        5..=8 => (target.1, target.0),
        _ => target,
    };
    // SAFETY: tj3Init's handle is owned by Handle; every buffer outlives the call that reads or writes it.
    unsafe {
        let handle = (turbo.init)(INIT_DECOMPRESS);
        if handle.is_null() {
            return Err("tj3Init failed".into());
        }
        let handle = Handle(handle, turbo.destroy);
        if (turbo.header)(handle.0, bytes.as_ptr(), bytes.len()) != 0 {
            return Err("not a JPEG libjpeg-turbo reads".into());
        }
        let (sw, sh) = (
            (turbo.get)(handle.0, PARAM_WIDTH),
            (turbo.get)(handle.0, PARAM_HEIGHT),
        );
        if sw <= 0 || sh <= 0 {
            return Err(format!("{sw}x{sh} is not a picture size"));
        }
        let scaled = |(num, denom): (c_int, c_int)| {
            (
                (sw * num + denom - 1) / denom,
                (sh * num + denom - 1) / denom,
            )
        };
        let fits = EIGHTHS
            .iter()
            .position(|&factor| {
                let (w, h) = scaled(factor);
                w as u32 >= stored.0 && h as u32 >= stored.1
            })
            .unwrap_or(EIGHTHS.len() - 1);
        let (num, denom) = EIGHTHS[(fits + STEP_ABOVE).min(EIGHTHS.len() - 1)];
        if (turbo.scale)(handle.0, Scaling { num, denom }) != 0 {
            return Err("tj3SetScalingFactor failed".into());
        }
        let (dw, dh) = scaled((num, denom));
        // The scaled decode is all that is allocated, so the bound applies to it, not to the source.
        if (dw as u64) * (dh as u64) > MAX_SOURCE_PIXELS {
            return Err(format!(
                "{sw}x{sh} at {num}/{denom} is outside the decode bound"
            ));
        }
        // Three bytes a pixel; the reduction writes the four-byte BGRA rows the window draws.
        let mut decoded = vec![0u8; dw as usize * dh as usize * 3];
        let pitch = dw * 3;
        let pixels = decoded.as_mut_ptr();
        if (turbo.decompress)(
            handle.0,
            bytes.as_ptr(),
            bytes.len(),
            pixels,
            pitch,
            PIXEL_RGB,
        ) != 0
        {
            return Err("tj3Decompress8 failed".into());
        }
        let size = (dw as u32, dh as u32);
        let held = crate::g2::quick_look_overlay::photo_frames::within_source(size, stored);
        // At equal sizes every Catmull-Rom weight but the centre's is zero, so the pass is an exact RGB to BGRA copy.
        let reduced =
            crate::g2::quick_look_overlay::resize::reduce::<3>(&decoded, size, held, [2, 1, 0, 3]);
        drop(decoded);
        let stored = image::RgbaImage::from_raw(held.0, held.1, reduced).ok_or("short buffer")?;
        let mut upright = image::DynamicImage::ImageRgba8(stored);
        upright.apply_orientation(orientation);
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(
            upright.into_rgba8(),
        )])))
    }
}
