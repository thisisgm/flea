// `flea --thumb-worker`: libffmpegthumbnailer linked once, then one forked and confined child per video (src/forkjail.rs); see AGENTS.md "Thumbnail worker".
use crate::backend::sandbox;
use crate::backend::thumbs::JOB_TIMEOUT;
use crate::fdpass;
pub use flea::forkjail::*;
use std::ffi::{c_void, CStr};
use std::io::Write;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int};
use std::time::Duration;

// The worker's first byte when the decoder library is missing; READY and NO_LANDLOCK come from forkjail.
pub const NO_LIBRARY: u8 = b'L';
// The backend cancels a running video with forkjail's CANCEL and hears CANCELLED back.
pub const CANCEL_VIDEO: u8 = CANCEL;
pub const VIDEO_CANCELLED: u8 = CANCELLED;
// A request is the thumbnail size as four little-endian bytes and then the film-strip flag.
pub const REQUEST_BYTES: usize = 5;
pub(crate) const IDLE_ENV: &str = "FLEA_THUMB_WORKER_IDLE_MS";
const DEFAULT_IDLE_MS: u64 = 15_000;
// ffmpegthumbnailer 2.3 (.so.4) and 2.4 (.so.5) share identical C struct layouts (checked against 2.4.2 videothumbnailerc.h in Nix installCheckPhase).
pub const SONAME: &CStr = c"libffmpegthumbnailer.so.4";
const SONAME_V5: &CStr = c"libffmpegthumbnailer.so.5";
// The path libav is handed: the child keeps its input on forkjail's INPUT_FD.
const INPUT_PATH: &CStr = c"/proc/self/fd/3";
// A larger request is not a thumbnail, and the pool only ever asks for THUMB_SIZE.
const MAX_SIZE: u32 = 1024;
// dlopen(3) RTLD_NOW, so a library missing a symbol fails at load and never inside a child.
const RTLD_NOW: c_int = 2;
// The thumbnail jail's limits, the same values prlimit applies on the exec path.
const LIMITS: Limits = Limits {
    cpu_seconds: sandbox::CPU_SECONDS,
    address_space: sandbox::ADDRESS_SPACE_BYTES,
    file_size: sandbox::THUMB_FILE_BYTES,
};

// video_thumbnailer from ffmpegthumbnailer 2.3/2.4 videothumbnailerc.h (layout verified in Nix installCheckPhase); only overlay_film_strip is written.
#[repr(C)]
struct VideoThumbnailer {
    thumbnail_size: c_int,
    seek_percentage: c_int,
    seek_time: *mut c_char,
    overlay_film_strip: c_int,
    workaround_bugs: c_int,
    thumbnail_image_quality: c_int,
    thumbnail_image_type: c_int,
    av_format_context: *mut c_void,
    maintain_aspect_ratio: c_int,
    prefer_embedded_metadata: c_int,
    tdata: *mut c_void,
}

// image_data from the same header; the library fills it with the encoded PNG.
#[repr(C)]
struct ImageData {
    ptr: *mut u8,
    size: c_int,
    width: c_int,
    height: c_int,
    source: c_int,
    internal: *mut c_void,
}

type Create = unsafe extern "C" fn() -> *mut VideoThumbnailer;
type SetSize = unsafe extern "C" fn(*mut VideoThumbnailer, c_int, c_int) -> c_int;
type CreateImageData = unsafe extern "C" fn() -> *mut ImageData;
type ToBuffer = unsafe extern "C" fn(*mut VideoThumbnailer, *const c_char, *mut ImageData) -> c_int;
type ForceCpuCount = unsafe extern "C" fn(c_int);

// std already links the system libc, so every symbol is declared here rather than taking a crate.
unsafe extern "C" {
    fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct Decoder {
    create: Create,
    set_size: SetSize,
    create_image_data: CreateImageData,
    to_buffer: ToBuffer,
}

impl Decoder {
    // corner: the handle is never dlclose()d, because every child borrows it until this process exits.
    fn load(soname: &CStr) -> Option<Decoder> {
        unsafe {
            let library = dlopen(soname.as_ptr(), RTLD_NOW);
            if library.is_null() {
                return None;
            }
            let entry = |symbol: &CStr| {
                let found = dlsym(library, symbol.as_ptr());
                (!found.is_null()).then_some(found)
            };
            // One libav thread per video: the scale filter sizes its pool from av_cpu_count().
            if let Some(force) = entry(c"av_cpu_force_count") {
                std::mem::transmute::<*mut c_void, ForceCpuCount>(force)(1);
            }
            Some(Decoder {
                create: std::mem::transmute::<*mut c_void, Create>(entry(
                    c"video_thumbnailer_create",
                )?),
                set_size: std::mem::transmute::<*mut c_void, SetSize>(entry(
                    c"video_thumbnailer_set_size",
                )?),
                create_image_data: std::mem::transmute::<*mut c_void, CreateImageData>(entry(
                    c"video_thumbnailer_create_image_data",
                )?),
                to_buffer: std::mem::transmute::<*mut c_void, ToBuffer>(entry(
                    c"video_thumbnailer_generate_thumbnail_to_buffer",
                )?),
            })
        }
    }

    // `-s N` is set_size(N, N), measured against the CLI on portrait clips where (N, 0) differs, and `-f` is overlay_film_strip.
    fn generate(&self, size: c_int, film_strip: bool) -> i32 {
        unsafe {
            let thumbnailer = (self.create)();
            let image = (self.create_image_data)();
            if thumbnailer.is_null() || image.is_null() {
                return CHILD_MACHINE;
            }
            (self.set_size)(thumbnailer, size, size);
            (*thumbnailer).overlay_film_strip = c_int::from(film_strip);
            if (self.to_buffer)(thumbnailer, INPUT_PATH.as_ptr(), image) != 0
                || (*image).ptr.is_null()
                || (*image).size <= 0
            {
                return CHILD_REFUSED;
            }
            let png = std::slice::from_raw_parts((*image).ptr, (*image).size as usize);
            let mut out = std::fs::File::from_raw_fd(OUTPUT_FD);
            if out.write_all(png).is_err() {
                return CHILD_MACHINE;
            }
            CHILD_OK
        }
    }
}

// Sample request: payload [0, 1, 0, 0, 1] (size 256, film strip on), descriptors [input, output, reply].
fn plan<'a>(payload: &[u8], decoder: &'a Decoder) -> Option<Plan<'a>> {
    let size = if payload.len() == REQUEST_BYTES {
        u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]])
    } else {
        0
    };
    if size == 0 || size > MAX_SIZE {
        return None;
    }
    let film_strip = payload[4] != 0;
    Some(Plan {
        limits: LIMITS,
        deadline: JOB_TIMEOUT,
        work: Box::new(move || decoder.generate(size as c_int, film_strip)),
    })
}

const MIN_IDLE_MS: u64 = 50;
const MAX_IDLE_MS: u64 = 600_000;

fn idle_timeout() -> Duration {
    let ms = std::env::var(IDLE_ENV)
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(DEFAULT_IDLE_MS, |value| {
            value.clamp(MIN_IDLE_MS, MAX_IDLE_MS)
        });
    Duration::from_millis(ms)
}

// The whole process: stdin is the request socket, and the first byte says whether this worker can serve.
pub fn run() -> i32 {
    let requests = unsafe { OwnedFd::from_raw_fd(0) };
    forbid_dumping();
    let Some(decoder) = Decoder::load(SONAME).or_else(|| Decoder::load(SONAME_V5)) else {
        let _ = fdpass::send_byte(&requests, NO_LIBRARY);
        return 1;
    };
    let Some(abi) = landlock_abi() else {
        let _ = fdpass::send_byte(&requests, NO_LANDLOCK);
        return 1;
    };
    if fdpass::send_byte(&requests, READY).is_err() {
        return 1;
    }
    serve_until_idle(&requests, abi, idle_timeout(), &|payload| {
        plan(payload, &decoder)
    })
}

// The split test files reach the job's descriptors, clock and libc calls through these.
#[cfg(test)]
use std::os::fd::{AsRawFd, IntoRawFd};
#[cfg(test)]
use std::os::raw::c_long;
#[cfg(test)]
use std::time::Instant;
#[cfg(test)]
unsafe extern "C" {
    fn _exit(code: c_int) -> !;
    fn fork() -> c_int;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn pidfd_open(pid: c_int, flags: u32) -> c_int;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn dup2(old: c_int, new: c_int) -> c_int;
    fn close_range(first: u32, last: u32, flags: c_int) -> c_int;
}

#[cfg(test)]
#[path = "thumbworker_threads_tests.rs"]
mod threads_tests;

#[cfg(test)]
#[path = "thumbworker_cancel_tests.rs"]
mod cancel_tests;

#[cfg(test)]
#[path = "thumbworker_confine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "thumbworker_filter_tests.rs"]
mod filter_tests;

#[cfg(test)]
#[path = "thumbworker_verdict_tests.rs"]
mod verdict_tests;
