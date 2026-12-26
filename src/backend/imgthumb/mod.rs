// `flea --image-thumb-worker`: zero-dep dlopen image codecs loaded once, one confined forkjail child per image.
mod audio_art;
pub(crate) mod container;
mod decode;
pub mod exif;
mod freetype;
pub(crate) mod handoff;
mod hdr;
mod jpeg_child;
pub mod jpeglib;
pub mod link;
pub mod pngio;
mod psd;
mod qoi;
pub(in crate::backend) mod routes;
pub mod scale;
mod tga;
pub mod turbo;
pub mod webp;
pub(crate) mod zip_directory;
mod zip_thumb;

use crate::backend::sandbox;
use crate::backend::thumbs::JOB_TIMEOUT;
use crate::fdpass;
#[cfg(test)]
use decode::process_bytes;
pub(crate) use decode::DecodeError;
use container::JobError;
use decode::{decode_and_encode, read_bounded};
use flea::forkjail::{
    forbid_dumping, landlock_abi, serve_until_idle, Limits, Plan, RLimit, CHILD_BAD_IMAGE,
    CHILD_JOB_MACHINE, CHILD_MACHINE, CHILD_NO_CODEC, CHILD_NO_SPACE, CHILD_OK, CHILD_REFUSED,
    INPUT_FD, NO_LANDLOCK, OUTPUT_FD, READY,
};
pub(crate) use jpeg_child::process_embedded;
use std::ffi::{c_void, CStr};
use std::io::Write;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int};
use std::time::Duration;

pub const NO_LIBRARY: u8 = b'L';
pub const REQUEST_BYTES: usize = 5;
const RAW_PACK_FLAG: u8 = 0x80;
const TIER2_INPUT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_SIZE: u32 = flea::rawthumb::MAX_DIM;
pub const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_DIM: u32 = 32_768;
pub const IDLE_ENV: &str = "FLEA_IMAGE_WORKER_IDLE_MS";
const DEFAULT_IDLE_MS: u64 = 15_000;
const MIN_IDLE_MS: u64 = 50;
const MAX_IDLE_MS: u64 = 600_000;
// Linux RLIMIT_NOFILE is 7 on both x86_64 and aarch64.
const RLIMIT_NOFILE: c_int = 7;
const CHILD_NOFILE_LIMIT: u64 = 16;

const LIMITS: Limits = Limits {
    cpu_seconds: sandbox::CPU_SECONDS,
    address_space: sandbox::ADDRESS_SPACE_BYTES,
    file_size: sandbox::THUMB_FILE_BYTES,
};

const RTLD_NOW: c_int = 2;

unsafe extern "C" {
    fn setrlimit(resource: c_int, limit: *const RLimit) -> c_int;
    fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

pub(crate) fn open_lib(soname: &CStr) -> Option<*mut c_void> {
    // SAFETY: soname is a valid NUL-terminated CStr; library handle stays loaded for forked children.
    let lib = unsafe { dlopen(soname.as_ptr(), RTLD_NOW) };
    (!lib.is_null()).then_some(lib)
}

pub(crate) fn load_sym(lib: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    // SAFETY: lib is a valid non-null dlopen handle and name is a valid NUL-terminated CStr.
    let p = unsafe { dlsym(lib, name.as_ptr()) };
    (!p.is_null()).then_some(p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    ZipThumb,
    AudioArt,
    Font,
    Psd,
    Hdr,
    Tga,
    Jpeg,
    Png,
    Webp,
    Qoi,
    Dxf,
}

impl ImageFormat {
    pub fn as_byte(self) -> u8 {
        match self {
            ImageFormat::ZipThumb => 6,
            ImageFormat::AudioArt => 7,
            ImageFormat::Font => 8,
            ImageFormat::Psd => 9,
            ImageFormat::Hdr => 10,
            ImageFormat::Tga => 11,
            ImageFormat::Jpeg => 1,
            ImageFormat::Png => 2,
            ImageFormat::Webp => 3,
            ImageFormat::Qoi => 4,
            ImageFormat::Dxf => 5,
        }
    }

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            6 => Some(ImageFormat::ZipThumb),
            7 => Some(ImageFormat::AudioArt),
            8 => Some(ImageFormat::Font),
            9 => Some(ImageFormat::Psd),
            10 => Some(ImageFormat::Hdr),
            11 => Some(ImageFormat::Tga),
            1 => Some(ImageFormat::Jpeg),
            2 => Some(ImageFormat::Png),
            3 => Some(ImageFormat::Webp),
            4 => Some(ImageFormat::Qoi),
            5 => Some(ImageFormat::Dxf),
            _ => None,
        }
    }
}

pub(crate) struct DecodedImage {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub channels: usize,
}

#[derive(Clone, Copy)]
pub(crate) enum JpegCodec {
    Turbo(turbo::TurboLib),
    Jpeg62(jpeglib::JpegLib),
}

#[derive(Clone, Copy)]
pub(crate) struct Codecs {
    pub png: pngio::PngLib,
    pub jpeg: Option<JpegCodec>,
    pub webp: Option<webp::WebpLib>,
    freetype: Option<freetype::FreeTypeLib>,
}

impl Codecs {
    pub(crate) fn load() -> Option<Self> {
        let mut codecs = Self::load_raster()?;
        codecs.freetype = freetype::FreeTypeLib::load();
        Some(codecs)
    }

    pub(crate) fn load_raster() -> Option<Self> {
        let png = pngio::PngLib::load(pngio::SONAME)?;
        let jpeg = turbo::TurboLib::load(turbo::SONAME)
            .map(JpegCodec::Turbo)
            .or_else(|| jpeglib::JpegLib::load(jpeglib::SONAME).map(JpegCodec::Jpeg62));
        let webp = webp::WebpLib::load(webp::SONAME);
        Some(Self { png, jpeg, webp, freetype: None })
    }
}

pub(crate) fn dims_allowed(w: u32, h: u32) -> bool {
    w > 0
        && h > 0
        && w <= MAX_DIM
        && h <= MAX_DIM
        && u64::from(w) * u64::from(h) <= flea::tiffbudget::MAX_PIXELS
}

pub(crate) fn checked_pixel_len(w: u32, h: u32, channels: usize) -> Option<usize> {
    (w as usize).checked_mul(h as usize)?.checked_mul(channels)
}

fn tighten_nofile() -> bool {
    let limit = RLimit {
        current: CHILD_NOFILE_LIMIT,
        maximum: CHILD_NOFILE_LIMIT,
    };
    // SAFETY: limit points to a valid RLimit struct for setrlimit(RLIMIT_NOFILE).
    unsafe { setrlimit(RLIMIT_NOFILE, &limit) == 0 }
}

pub(crate) enum PackReply {
    Succeeded,
    Refused,
    BadFile,
    NoCodec,
    NoSpace,
    Gone,
}

fn write_error_exit(err: &std::io::Error) -> i32 {
    if err.kind() == std::io::ErrorKind::StorageFull {
        CHILD_NO_SPACE
    } else {
        CHILD_JOB_MACHINE
    }
}

fn handle_job(
    codecs: Codecs,
    size: u32,
    format: ImageFormat,
    pack_raw: bool,
    zip_kind: zip_thumb::Kind,
) -> i32 {
    if !tighten_nofile() {
        return CHILD_MACHINE;
    }
    if (format == ImageFormat::Webp && codecs.webp.is_none())
        || (format == ImageFormat::Jpeg && codecs.jpeg.is_none())
        || (format == ImageFormat::Font && codecs.freetype.is_none())
    {
        return CHILD_NO_CODEC;
    }
    if matches!(format, ImageFormat::ZipThumb | ImageFormat::AudioArt | ImageFormat::Psd) {
        return match container::decode(&codecs, size, format, zip_kind) {
            Ok(thumb) => write_thumb(thumb, pack_raw),
            Err(JobError::NoCodec) => CHILD_NO_CODEC,
            Err(JobError::Decode(DecodeError::Machine)) => CHILD_JOB_MACHINE,
            Err(JobError::Decode(DecodeError::Refused)) => CHILD_BAD_IMAGE,
        };
    }
    let limit = match format {
        ImageFormat::Font | ImageFormat::Hdr | ImageFormat::Tga => TIER2_INPUT_BYTES,
        ImageFormat::Qoi => qoi::MAX_INPUT,
        ImageFormat::Dxf => flea::dxf::MAX_INPUT_BYTES,
        _ => MAX_INPUT_BYTES,
    };
    let thumb = match read_bounded(INPUT_FD, limit).and_then(|input| {
        decode_and_encode(&codecs, &input, size, format, flea::tiffbudget::MAX_PIXELS)
    }) {
        Ok(thumb) => thumb,
        Err(DecodeError::Machine) => return CHILD_JOB_MACHINE,
        Err(DecodeError::Refused)
            if matches!(
                format,
                ImageFormat::Qoi | ImageFormat::Webp | ImageFormat::Dxf
            ) =>
        {
            return CHILD_BAD_IMAGE;
        }
        Err(DecodeError::Refused) => {
            return match format {
                ImageFormat::Font | ImageFormat::Hdr | ImageFormat::Tga => CHILD_BAD_IMAGE,
                _ => CHILD_REFUSED,
            };
        }
    };
    write_thumb(thumb, pack_raw)
}

fn write_thumb(thumb: decode::DecodedThumb, pack_raw: bool) -> i32 {
    let out_bytes = if pack_raw {
        let Some(packed) = flea::rawthumb::pack_bgra_and_png(
            &thumb.upright,
            thumb.width,
            thumb.height,
            thumb.channels,
            &thumb.png,
        ) else {
            return CHILD_REFUSED;
        };
        packed
    } else {
        thumb.png
    };
    // SAFETY: forkjail placed the job's write-only output file descriptor on OUTPUT_FD before calling work.
    let out_file = unsafe { std::fs::File::from_raw_fd(OUTPUT_FD) };
    let mut out = std::mem::ManuallyDrop::new(out_file);
    out.write_all(&out_bytes)
        .map_or_else(|err| write_error_exit(&err), |()| CHILD_OK)
}

fn plan<'a>(payload: &[u8], codecs: Codecs) -> Option<Plan<'a>> {
    if payload.len() != REQUEST_BYTES {
        return None;
    }
    let pack_raw = payload[4] & RAW_PACK_FLAG != 0;
    let format = ImageFormat::from_byte(payload[4] & !RAW_PACK_FLAG)?;
    // ZIP routes use the high byte of the size field for the archive kind.
    let (high, zip_kind) = if format == ImageFormat::ZipThumb {
        (0, zip_thumb::Kind::from_byte(payload[3])?)
    } else {
        (payload[3], zip_thumb::Kind::Automatic)
    };
    let size = u32::from_le_bytes([payload[0], payload[1], payload[2], high]);
    if size == 0 || size > MAX_SIZE {
        return None;
    }
    Some(Plan {
        limits: LIMITS,
        deadline: JOB_TIMEOUT,
        work: Box::new(move || handle_job(codecs, size, format, pack_raw, zip_kind)),
    })
}

fn idle_timeout() -> Duration {
    let ms = std::env::var(IDLE_ENV)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(DEFAULT_IDLE_MS, |v| v.clamp(MIN_IDLE_MS, MAX_IDLE_MS));
    Duration::from_millis(ms)
}

/// Dispatches private thumbnail worker flags.
pub fn dispatch(args: &[String]) -> Option<i32> {
    if args.get(1).is_some_and(|flag| flag == jpeg_child::FLAG) {
        return Some(jpeg_child::worker(&args[2..]));
    }
    if args.len() != 2 {
        return None;
    }
    match args[1].as_str() {
        "--thumb-worker" => Some(crate::backend::thumbworker::run()),
        "--image-thumb-worker" => Some(run()),
        _ => None,
    }
}

/// Persistent image thumbnail worker: stdin is the request socket, exits cleanly after idle timeout or EOF.
pub fn run() -> i32 {
    forbid_dumping();
    // SAFETY: backend hands the request socketpair end on stdin (fd 0) before exec.
    let requests = unsafe { OwnedFd::from_raw_fd(0) };
    let ready = match (Codecs::load(), landlock_abi()) {
        (None, _) => {
            let _ = fdpass::send_byte(&requests, NO_LIBRARY);
            return 1;
        }
        (Some(_), None) => {
            let _ = fdpass::send_byte(&requests, NO_LANDLOCK);
            return 1;
        }
        (Some(codecs), Some(abi)) => (codecs, abi),
    };
    if fdpass::send_byte(&requests, READY).is_err() {
        return 1;
    }
    serve_until_idle(&requests, ready.1, idle_timeout(), &|payload| {
        plan(payload, ready.0)
    })
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "worker_tests.rs"]
mod worker_tests;

#[cfg(test)]
#[path = "metadata_tests.rs"]
mod metadata_tests;

#[cfg(test)]
#[path = "aspect_tests.rs"]
mod aspect_tests;

#[cfg(test)]
mod test_codecs;
#[cfg(test)]
use test_codecs::{jpeg_codecs_for_tests, soname_present};

#[cfg(test)]
mod tier2_worker_tests;
