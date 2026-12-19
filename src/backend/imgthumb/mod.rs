// `flea --image-thumb-worker`: zero-dep dlopen image codecs loaded once, one confined forkjail child per image.
pub mod exif;
pub(crate) mod handoff;
pub mod jpeglib;
pub mod link;
pub mod pngio;
mod qoi;
pub mod scale;
pub mod turbo;
pub mod webp;

use crate::backend::sandbox;
use crate::backend::thumbs::JOB_TIMEOUT;
use crate::fdpass;
use flea::forkjail::{
    forbid_dumping, landlock_abi, serve_until_idle, Limits, Plan, RLimit, CHILD_MACHINE,
    CHILD_NO_SPACE, CHILD_OK, CHILD_REFUSED, INPUT_FD, NO_LANDLOCK, OUTPUT_FD, READY,
};
use std::ffi::{c_void, CStr};
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int};
use std::time::Duration;

pub const NO_LIBRARY: u8 = b'L';
pub const REQUEST_BYTES: usize = 5;
const RAW_PACK_FLAG: u8 = 0x80;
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
    Jpeg,
    Png,
    Webp,
    Qoi,
}

impl ImageFormat {
    pub fn as_byte(self) -> u8 {
        match self {
            ImageFormat::Jpeg => 1,
            ImageFormat::Png => 2,
            ImageFormat::Webp => 3,
            ImageFormat::Qoi => 4,
        }
    }

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(ImageFormat::Jpeg),
            2 => Some(ImageFormat::Png),
            3 => Some(ImageFormat::Webp),
            4 => Some(ImageFormat::Qoi),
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
}

impl Codecs {
    pub(crate) fn load() -> Option<Self> {
        let png = pngio::PngLib::load(pngio::SONAME)?;
        let jpeg = turbo::TurboLib::load(turbo::SONAME)
            .map(JpegCodec::Turbo)
            .or_else(|| jpeglib::JpegLib::load(jpeglib::SONAME).map(JpegCodec::Jpeg62));
        let webp = webp::WebpLib::load(webp::SONAME);
        Some(Self { png, jpeg, webp })
    }
}

#[cfg(test)]
fn soname_present(soname: &CStr) -> bool {
    open_lib(soname).is_some_and(|lib| {
        // SAFETY: lib is the reference acquired by this probe.
        assert_eq!(unsafe { libc::dlclose(lib) }, 0, "close {soname:?}");
        true
    })
}

#[cfg(test)]
fn jpeg_codecs_for_tests() -> (Option<turbo::TurboLib>, Option<jpeglib::JpegLib>, Codecs) {
    assert_eq!(turbo::SONAME, c"libturbojpeg.so.0");
    assert_eq!(jpeglib::SONAME, c"libjpeg.so.62");
    let turbo = soname_present(c"libturbojpeg.so.0")
        .then(|| turbo::TurboLib::load(turbo::SONAME).expect("load installed libturbojpeg.so.0"));
    let jpeg62 = soname_present(c"libjpeg.so.62")
        .then(|| jpeglib::JpegLib::load(jpeglib::SONAME).expect("load installed libjpeg.so.62"));
    let codecs = Codecs::load().expect("codecs");
    if turbo.is_some() || jpeg62.is_some() {
        assert!(codecs.jpeg.is_some(), "select an installed JPEG codec");
    }
    (turbo, jpeg62, codecs)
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

struct DecodedThumb {
    upright: Vec<u8>,
    width: u32,
    height: u32,
    channels: usize,
    png: Vec<u8>,
}

pub(crate) fn process_bytes(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
) -> Option<Vec<u8>> {
    Some(decode_and_encode(codecs, bytes, size, format)?.png)
}

// Applies EXIF orientation and aspect-preserving downscale before encoding PNG.
fn decode_and_encode(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
) -> Option<DecodedThumb> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES || size == 0 || size > MAX_SIZE {
        return None;
    }
    let (decoded, orient) = match format {
        ImageFormat::Jpeg => {
            let orient = exif::jpeg_metadata(bytes)?;
            let dec = match codecs.jpeg? {
                JpegCodec::Turbo(lib) => lib.decode(bytes, size)?,
                JpegCodec::Jpeg62(lib) => lib.decode(bytes, size)?,
            };
            (dec, orient)
        }
        ImageFormat::Png => {
            if exif::png_needs_fallback(bytes) {
                return None;
            }
            (codecs.png.decode(bytes)?, 1)
        }
        ImageFormat::Webp => {
            if exif::webp_needs_fallback(bytes) {
                return None;
            }
            (codecs.webp?.decode(bytes, size)?, 1)
        }
        ImageFormat::Qoi => (qoi::decode(bytes)?, 1),
    };
    let (tw, th) = scale::fit_box(decoded.source_width, decoded.source_height, size);
    let scaled = scale::downscale(
        decoded.pixels,
        decoded.width,
        decoded.height,
        tw,
        th,
        decoded.channels,
    )?;
    let (upright, width, height) =
        exif::apply_orientation(scaled, tw, th, decoded.channels, orient)?;
    let png = codecs
        .png
        .encode(&upright, width, height, decoded.channels)?;
    Some(DecodedThumb {
        upright,
        width,
        height,
        channels: decoded.channels,
        png,
    })
}

fn read_bounded(fd: std::os::fd::RawFd, max_bytes: usize) -> Option<Vec<u8>> {
    // SAFETY: forkjail placed the job's read-only input file descriptor on INPUT_FD before calling work.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut reader = std::mem::ManuallyDrop::new(file);
    let cap = reader
        .metadata()
        .ok()
        .and_then(|m| usize::try_from(m.len()).ok())
        .map_or(0, |n| n.min(max_bytes));
    let mut buf = Vec::with_capacity(cap);
    let mut limited = (&mut *reader).take((max_bytes + 1) as u64);
    if limited.read_to_end(&mut buf).is_err() || buf.is_empty() || buf.len() > max_bytes {
        return None;
    }
    Some(buf)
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
    NoSpace,
    Gone,
}

fn write_error_exit(err: &std::io::Error) -> i32 {
    if err.kind() == std::io::ErrorKind::StorageFull {
        CHILD_NO_SPACE
    } else {
        CHILD_MACHINE
    }
}

fn handle_job(codecs: Codecs, size: u32, format: ImageFormat, pack_raw: bool) -> i32 {
    if !tighten_nofile() {
        return CHILD_MACHINE;
    }
    let Some(input) = read_bounded(
        INPUT_FD,
        match format {
            ImageFormat::Qoi => qoi::MAX_INPUT,
            _ => MAX_INPUT_BYTES,
        },
    ) else {
        return CHILD_REFUSED;
    };
    let Some(thumb) = decode_and_encode(&codecs, &input, size, format) else {
        return CHILD_REFUSED;
    };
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
    let size = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let pack_raw = (payload[4] & RAW_PACK_FLAG) != 0;
    let format = ImageFormat::from_byte(payload[4] & !RAW_PACK_FLAG)?;
    if size == 0 || size > MAX_SIZE {
        return None;
    }
    Some(Plan {
        limits: LIMITS,
        deadline: JOB_TIMEOUT,
        work: Box::new(move || handle_job(codecs, size, format, pack_raw)),
    })
}

fn idle_timeout() -> Duration {
    let ms = std::env::var(IDLE_ENV)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(DEFAULT_IDLE_MS, |v| v.clamp(MIN_IDLE_MS, MAX_IDLE_MS));
    Duration::from_millis(ms)
}

/// Dispatches both `--thumb-worker` (video) and `--image-thumb-worker` (image) private backend flags.
pub fn dispatch(args: &[String]) -> Option<i32> {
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
