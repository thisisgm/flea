// Zero-dependency dlopen wrapper for libturbojpeg.so.0 with hardware DCT scaling and CMYK rejection.
use super::exif::JPEG_SOI;
use super::scale::fit_box;
use super::{checked_pixel_len, dims_allowed, load_sym, open_lib, DecodeError, DecodedImage};
use std::ffi::{c_void, CStr};
use std::os::raw::{c_int, c_ulong};

pub(crate) const SONAME: &CStr = c"libturbojpeg.so.0";

const TJPF_RGB: c_int = 0;
const TJCS_CMYK: c_int = 3;
const TJCS_YCCK: c_int = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct TjScalingFactor {
    num: c_int,
    denom: c_int,
}

type TjInitDecompress = unsafe extern "C" fn() -> *mut c_void;
type TjDecompressHeader3 = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    c_ulong,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_int,
) -> c_int;
type TjGetScalingFactors = unsafe extern "C" fn(*mut c_int) -> *const TjScalingFactor;
type TjDecompress2 = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    c_ulong,
    *mut u8,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
) -> c_int;
type TjDestroy = unsafe extern "C" fn(*mut c_void) -> c_int;

struct Handle(*mut c_void, TjDestroy);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: self.0 came from tjInitDecompress and is destroyed exactly once here.
        unsafe { (self.1)(self.0) };
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TurboLib {
    init: TjInitDecompress,
    header3: TjDecompressHeader3,
    scaling_factors: TjGetScalingFactors,
    decompress2: TjDecompress2,
    destroy: TjDestroy,
}

/// Scales `dim` by `num / denom` using libjpeg-turbo's ceiling rounding formula TJSCALED.
pub(crate) fn tj_scaled(dim: u32, num: u32, denom: u32) -> u32 {
    if denom == 0 {
        return dim;
    }
    ((u64::from(dim) * u64::from(num) + u64::from(denom) - 1) / u64::from(denom)) as u32
}

/// Picks the smallest DCT scaling factor <= 1/1 whose scaled dimensions still cover `(tw, th)`.
pub(crate) fn pick_scaling(
    sw: u32,
    sh: u32,
    tw: u32,
    th: u32,
    factors: &[(u32, u32)],
) -> (u32, u32) {
    if sw <= tw && sh <= th {
        return (1, 1);
    }
    let mut best: Option<((u32, u32), u64)> = None;
    for &(num, denom) in factors {
        if num == 0 || denom == 0 || num > denom {
            continue;
        }
        let dw = tj_scaled(sw, num, denom);
        let dh = tj_scaled(sh, num, denom);
        if dw >= tw && dh >= th {
            let area = u64::from(dw) * u64::from(dh);
            if best.is_none_or(|(_, best_area)| area < best_area) {
                best = Some(((num, denom), area));
            }
        }
    }
    best.map_or((1, 1), |(sf, _)| sf)
}

impl TurboLib {
    pub(crate) fn load(soname: &CStr) -> Option<Self> {
        let lib = open_lib(soname)?;
        let init_p = load_sym(lib, c"tjInitDecompress")?;
        let header3_p = load_sym(lib, c"tjDecompressHeader3")?;
        let scaling_p = load_sym(lib, c"tjGetScalingFactors")?;
        let decompress2_p = load_sym(lib, c"tjDecompress2")?;
        let destroy_p = load_sym(lib, c"tjDestroy")?;
        // SAFETY: symbols come from libturbojpeg.so.0 and match turbojpeg.h signatures.
        unsafe {
            Some(Self {
                init: std::mem::transmute::<*mut c_void, TjInitDecompress>(init_p),
                header3: std::mem::transmute::<*mut c_void, TjDecompressHeader3>(header3_p),
                scaling_factors: std::mem::transmute::<*mut c_void, TjGetScalingFactors>(scaling_p),
                decompress2: std::mem::transmute::<*mut c_void, TjDecompress2>(decompress2_p),
                destroy: std::mem::transmute::<*mut c_void, TjDestroy>(destroy_p),
            })
        }
    }

    #[cfg(test)]
    pub(crate) fn with_failed_init(self) -> Self {
        unsafe extern "C" fn fail() -> *mut c_void {
            std::ptr::null_mut()
        }
        Self { init: fail, ..self }
    }

    /// Decodes a JPEG into RGB at the smallest hardware DCT scale covering `fit_box(sw, sh, size)`.
    pub(crate) fn decode(
        &self,
        bytes: &[u8],
        target_size: u32,
    ) -> Result<DecodedImage, DecodeError> {
        if bytes.len() < 4 || !bytes.starts_with(&JPEG_SOI) {
            return Err(DecodeError::Refused);
        }
        // SAFETY: tjInitDecompress takes no arguments and returns a fresh handle or NULL.
        let raw_handle = unsafe { (self.init)() };
        if raw_handle.is_null() {
            return Err(DecodeError::Machine);
        }
        let handle = Handle(raw_handle, self.destroy);
        let (mut sw, mut sh, mut subsamp, mut colorspace) = (0, 0, 0, 0);
        // SAFETY: handle.0 is valid, bytes is valid for bytes.len(), and all out pointers are writable.
        let hdr = unsafe {
            (self.header3)(
                handle.0,
                bytes.as_ptr(),
                bytes.len() as c_ulong,
                &mut sw,
                &mut sh,
                &mut subsamp,
                &mut colorspace,
            )
        };
        if hdr != 0 || sw <= 0 || sh <= 0 || colorspace == TJCS_CMYK || colorspace == TJCS_YCCK {
            return Err(DecodeError::Refused);
        }
        let (sw_u, sh_u) = (sw as u32, sh as u32);
        if !dims_allowed(sw_u, sh_u) {
            return Err(DecodeError::Refused);
        }
        let (tw, th) = fit_box(sw_u, sh_u, target_size);
        let mut num_factors: c_int = 0;
        // SAFETY: tjGetScalingFactors returns a static array of num_factors entries or NULL.
        let ptr = unsafe { (self.scaling_factors)(&mut num_factors) };
        let mut factors = Vec::new();
        if !ptr.is_null() && num_factors > 0 {
            // SAFETY: ptr points to num_factors valid TjScalingFactor elements owned by libturbojpeg.
            let slice = unsafe { std::slice::from_raw_parts(ptr, num_factors as usize) };
            for sf in slice {
                if sf.num > 0 && sf.denom > 0 {
                    factors.push((sf.num as u32, sf.denom as u32));
                }
            }
        }
        let (num, denom) = pick_scaling(sw_u, sh_u, tw, th, &factors);
        let dw = tj_scaled(sw_u, num, denom);
        let dh = tj_scaled(sh_u, num, denom);
        if !dims_allowed(dw, dh) {
            return Err(DecodeError::Refused);
        }
        let buf_len = checked_pixel_len(dw, dh, 3).ok_or(DecodeError::Refused)?;
        let pitch = (dw as usize)
            .checked_mul(3)
            .and_then(|row_bytes| c_int::try_from(row_bytes).ok())
            .ok_or(DecodeError::Refused)?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(buf_len)
            .map_err(|_| DecodeError::Machine)?;
        pixels.resize(buf_len, 0);
        // SAFETY: pixels holds dw * dh * 3 bytes matching pitch=dw*3, height=dh, TJPF_RGB.
        let dec = unsafe {
            (self.decompress2)(
                handle.0,
                bytes.as_ptr(),
                bytes.len() as c_ulong,
                pixels.as_mut_ptr(),
                dw as c_int,
                pitch,
                dh as c_int,
                TJPF_RGB,
                0,
            )
        };
        if dec != 0 {
            return Err(DecodeError::Refused);
        }
        Ok(DecodedImage {
            pixels,
            width: dw,
            height: dh,
            source_width: sw_u,
            source_height: sh_u,
            channels: 3,
        })
    }
}
