// Optional zero-dependency dlopen wrapper for libwebp.so.7 with native scaled RGBA/RGB decode.
use super::exif::{RIFF_MAGIC, WEBP_HEADER_BYTES, WEBP_MAGIC};
use super::scale::fit_box;
use super::{checked_pixel_len, dims_allowed, load_sym, open_lib, DecodeError, DecodedImage};
use std::ffi::CStr;
use std::os::raw::c_int;

pub(crate) const SONAME: &CStr = c"libwebp.so.7";

const WEBP_DECODER_ABI_VERSION: c_int = 0x0209;
const VP8_STATUS_OK: c_int = 0;
const VP8_STATUS_OUT_OF_MEMORY: c_int = 1;
const MODE_RGB: c_int = 0;
const MODE_RGBA: c_int = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct WebPBitstreamFeatures {
    width: c_int,
    height: c_int,
    has_alpha: c_int,
    has_animation: c_int,
    format: c_int,
    pad: [u32; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WebPRgbaBuffer {
    rgba: *mut u8,
    stride: c_int,
    size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WebPYuvaBuffer {
    y: *mut u8,
    u: *mut u8,
    v: *mut u8,
    a: *mut u8,
    y_stride: c_int,
    u_stride: c_int,
    v_stride: c_int,
    a_stride: c_int,
    y_size: usize,
    u_size: usize,
    v_size: usize,
    a_size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
union WebPDecUnion {
    rgba: WebPRgbaBuffer,
    yuva: WebPYuvaBuffer,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WebPDecBuffer {
    colorspace: c_int,
    width: c_int,
    height: c_int,
    is_external_memory: c_int,
    u: WebPDecUnion,
    pad: [u32; 4],
    private_memory: *mut u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WebPDecoderOptions {
    bypass_filtering: c_int,
    no_fancy_upsampling: c_int,
    use_cropping: c_int,
    crop_left: c_int,
    crop_top: c_int,
    crop_width: c_int,
    crop_height: c_int,
    use_scaling: c_int,
    scaled_width: c_int,
    scaled_height: c_int,
    use_threads: c_int,
    dithering_strength: c_int,
    flip: c_int,
    alpha_dithering_strength: c_int,
    pad: [u32; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WebPDecoderConfig {
    input: WebPBitstreamFeatures,
    output: WebPDecBuffer,
    options: WebPDecoderOptions,
}

type InitConfig = unsafe extern "C" fn(*mut WebPDecoderConfig, c_int) -> c_int;
type GetFeatures =
    unsafe extern "C" fn(*const u8, usize, *mut WebPBitstreamFeatures, c_int) -> c_int;
type Decode = unsafe extern "C" fn(*const u8, usize, *mut WebPDecoderConfig) -> c_int;
type FreeDecBuffer = unsafe extern "C" fn(*mut WebPDecBuffer);

#[derive(Clone, Copy)]
pub(crate) struct WebpLib {
    init_config: InitConfig,
    get_features: GetFeatures,
    decode: Decode,
    free_buffer: FreeDecBuffer,
}

impl WebpLib {
    pub(crate) fn load(soname: &CStr) -> Option<Self> {
        let lib = open_lib(soname)?;
        let init_p = load_sym(lib, c"WebPInitDecoderConfigInternal")?;
        let feat_p = load_sym(lib, c"WebPGetFeaturesInternal")?;
        let dec_p = load_sym(lib, c"WebPDecode")?;
        let free_p = load_sym(lib, c"WebPFreeDecBuffer")?;
        // SAFETY: symbols come from libwebp.so.7 and match webp/decode.h ABI 0x0209 prototypes.
        unsafe {
            Some(Self {
                init_config: std::mem::transmute::<*mut std::ffi::c_void, InitConfig>(init_p),
                get_features: std::mem::transmute::<*mut std::ffi::c_void, GetFeatures>(feat_p),
                decode: std::mem::transmute::<*mut std::ffi::c_void, Decode>(dec_p),
                free_buffer: std::mem::transmute::<*mut std::ffi::c_void, FreeDecBuffer>(free_p),
            })
        }
    }

    /// Decodes a static WebP image directly at aspect-preserving target size; rejects animations for fallback.
    pub(super) fn decode(
        &self,
        bytes: &[u8],
        target_size: u32,
    ) -> Result<DecodedImage, DecodeError> {
        if bytes.len() < WEBP_HEADER_BYTES
            || &bytes[0..4] != RIFF_MAGIC
            || &bytes[8..12] != WEBP_MAGIC
        {
            return Err(DecodeError::Refused);
        }
        // SAFETY: WebPDecoderConfig is plain C data initialized via WebPInitDecoderConfigInternal below.
        let mut cfg: WebPDecoderConfig = unsafe { std::mem::zeroed() };
        // SAFETY: cfg is a valid writable WebPDecoderConfig matching WEBP_DECODER_ABI_VERSION.
        if unsafe { (self.init_config)(&mut cfg, WEBP_DECODER_ABI_VERSION) } == 0 {
            return Err(DecodeError::Machine);
        }
        // SAFETY: bytes is valid for bytes.len() and cfg.input is writable.
        let feat = unsafe {
            (self.get_features)(
                bytes.as_ptr(),
                bytes.len(),
                &mut cfg.input,
                WEBP_DECODER_ABI_VERSION,
            )
        };
        if feat == VP8_STATUS_OUT_OF_MEMORY {
            return Err(DecodeError::Machine);
        }
        if feat != VP8_STATUS_OK || cfg.input.has_animation != 0 {
            return Err(DecodeError::Refused);
        }
        if cfg.input.width <= 0 || cfg.input.height <= 0 {
            return Err(DecodeError::Refused);
        }
        let (sw, sh) = (cfg.input.width as u32, cfg.input.height as u32);
        if !dims_allowed(sw, sh) {
            return Err(DecodeError::Refused);
        }
        let (tw, th) = fit_box(sw, sh, target_size);
        if tw == 0 || th == 0 {
            return Err(DecodeError::Refused);
        }
        let channels = if cfg.input.has_alpha != 0 { 4 } else { 3 };
        let stride = c_int::try_from(tw as usize * channels).map_err(|_| DecodeError::Refused)?;
        let buf_len = checked_pixel_len(tw, th, channels).ok_or(DecodeError::Refused)?;
        let mut pixels = vec![0u8; buf_len];
        cfg.output.colorspace = if channels == 4 { MODE_RGBA } else { MODE_RGB };
        cfg.output.is_external_memory = 1;
        cfg.output.u.rgba = WebPRgbaBuffer {
            rgba: pixels.as_mut_ptr(),
            stride,
            size: buf_len,
        };
        if tw < sw || th < sh {
            cfg.options.use_scaling = 1;
            cfg.options.scaled_width = tw as c_int;
            cfg.options.scaled_height = th as c_int;
        }
        // SAFETY: pixels holds buf_len writable bytes matching stride and scaled dimensions.
        let status = unsafe { (self.decode)(bytes.as_ptr(), bytes.len(), &mut cfg) };
        // SAFETY: cfg.output was initialized by WebPInitDecoderConfigInternal and is freed once.
        unsafe { (self.free_buffer)(&mut cfg.output) };
        if status == VP8_STATUS_OUT_OF_MEMORY {
            return Err(DecodeError::Machine);
        }
        if status != VP8_STATUS_OK {
            return Err(DecodeError::Refused);
        }
        Ok(DecodedImage {
            pixels,
            width: tw,
            height: th,
            source_width: sw,
            source_height: sh,
            channels,
        })
    }
}
