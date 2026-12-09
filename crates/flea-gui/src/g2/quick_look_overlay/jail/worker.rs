//! `flea-gui --preview-worker`: the picture decoders warmed once inside bubblewrap, then one forked, confined child per picture.
use super::fdpass;
use super::forkjail::{self, Limits, Plan};
use super::wire::{self, Mode};
use crate::g2::quick_look_overlay::{photo, raster, RasterRefusal};
use gpui::{RenderImage, SvgRenderer};
use std::ffi::{c_char, c_int, c_uint};
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Once};
use std::time::Duration;

/// The argument that turns the GUI binary into its own preview worker.
pub const FLAG: &str = "--preview-worker";
/// A picture's limits: the CPU a large PNG or a long animation needs on a slow box, and room for its decode.
pub const LIMITS: Limits = Limits {
    cpu_seconds: 30,
    address_space: 4 * 1024 * 1024 * 1024,
};
/// A picture's wall clock, after which its child is killed and the card says it could not be read.
pub const DEADLINE: Duration = Duration::from_secs(15);

// memfd_create(2) flags and fcntl(2) sealing, from linux/memfd.h and linux/fcntl.h.
pub(super) const MFD_CLOEXEC: c_uint = 1;
pub(super) const MFD_ALLOW_SEALING: c_uint = 2;
pub const F_ADD_SEALS: c_int = 1033;
pub const F_GET_SEALS: c_int = 1034;
pub(super) const F_SEAL_SEAL: c_int = 1;
/// The seals that freeze an answer's size and bytes; the window refuses a memfd missing any of them.
pub const FROZEN: c_int = 2 | 4 | 8;

extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
}

// A one-word SVG, rendered by the worker at warm-up so the font database is built once and every child inherits it.
const WARM_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><text y="12">Aa</text></svg>"#;

/// The worker process: stdin is the request socket, and the first byte says whether it can serve.
pub fn run() -> i32 {
    // SAFETY: the window hands the worker its end of the request socket as stdin, and nothing else owns fd 0.
    let requests = unsafe { OwnedFd::from_raw_fd(0) };
    forkjail::forbid_dumping();
    let Some(abi) = forkjail::landlock_abi() else {
        let _ = fdpass::send_byte(&requests, forkjail::NO_LANDLOCK);
        return 1;
    };
    let renderer = SvgRenderer::new(Arc::new(()));
    if fdpass::send_byte(&requests, forkjail::READY).is_err() {
        return 1;
    }
    // The decoders load after READY one at a time between requests; a job that needs one first loads it in plan.
    let mut step = 0;
    forkjail::serve_idle(
        &requests,
        abi,
        &|payload| plan(payload, &renderer),
        &mut || {
            step += 1;
            warm(step, &renderer)
        },
    )
}

extern "C" {
    fn malloc_trim(pad: usize) -> c_int;
}

/// Loads the decoders into the worker itself, one per idle step, so each child starts with them; false once all are in.
fn warm(step: usize, renderer: &SvgRenderer) -> bool {
    match step {
        1 => warm_for(Mode::First, renderer),
        2 => warm_for(Mode::Heif, renderer),
        3 => warm_for(Mode::Vector, renderer),
        _ => {
            // SAFETY: malloc_trim only returns the warm-up's freed heap to the system, so a child never copies those pages.
            unsafe { malloc_trim(0) };
            return false;
        }
    }
    true
}

// What a job of `mode` decodes with, loaded in the worker before the fork: the confined child cannot load it.
fn warm_for(mode: Mode, renderer: &SvgRenderer) {
    static FONTS: Once = Once::new();
    match mode {
        Mode::First | Mode::Sharp => {
            super::turbo::warm();
        }
        Mode::Heif => {
            crate::g2::quick_look_overlay::decode::heif_warm(
                crate::g2::quick_look_overlay::decode::LIBHEIF,
            );
        }
        Mode::Vector | Mode::CompressedVector => FONTS.call_once(|| {
            let _ = raster::default_raster(renderer.clone())(WARM_SVG, (16, 16));
        }),
        Mode::Picture => {}
    }
}

fn plan<'a>(payload: &[u8], renderer: &'a SvgRenderer) -> Option<Plan<'a>> {
    let (mode, target) = wire::parse_request(payload)?;
    warm_for(mode, renderer);
    Some(Plan {
        limits: LIMITS,
        deadline: DEADLINE,
        work: Box::new(move || job(mode, target, renderer)),
    })
}

// Runs in the confined child: the input is on forkjail's INPUT_FD and the answer goes out on OUTPUT_FD.
fn job(mode: Mode, target: (u32, u32), renderer: &SvgRenderer) -> i32 {
    // SAFETY: confine() left exactly the job's input on INPUT_FD, and this child owns it.
    let mut input = unsafe { File::from_raw_fd(forkjail::INPUT_FD) };
    // Final when a later request would repeat this decode: Sharp after a same-path First, or any host-decoded repeat.
    let exact = match mode {
        Mode::First => photo::sharp_matches_first(&mut input),
        Mode::Sharp => false,
        Mode::Vector | Mode::CompressedVector | Mode::Heif | Mode::Picture => true,
    };
    let output = forkjail::OUTPUT_FD;
    if matches!(mode, Mode::First | Mode::Sharp) {
        if let Some(code) = super::stream::animation(&mut input, mode, target, output) {
            return code;
        }
    }
    let kind = if exact {
        wire::PIXELS_FINAL
    } else {
        wire::PIXELS
    };
    match decode_open(input, mode, target, renderer) {
        Ok(image) => {
            match wire::views(&image).and_then(|frames| send_pixels(output, &frames, kind)) {
                Some(()) => forkjail::CHILD_OK,
                None => forkjail::CHILD_MACHINE,
            }
        }
        Err(RasterRefusal::TooLarge) => {
            let _ = fdpass::send(output, &[wire::TOO_LARGE], &[]);
            forkjail::CHILD_REFUSED
        }
        Err(_) => forkjail::CHILD_REFUSED,
    }
}

// The name each host-decoded mode reads its bounds by; the worker never learns the real one.
fn bound_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Vector => "input.svg",
        Mode::CompressedVector => "input.svgz",
        Mode::Heif => "input.heic",
        _ => "input.tif",
    }
}

/// One decode of an open file, as the worker's child runs it and as unit tests run it in process.
pub fn decode_open(
    input: File,
    mode: Mode,
    target: (u32, u32),
    renderer: &SvgRenderer,
) -> Result<Arc<RenderImage>, RasterRefusal> {
    let unreadable = |_| RasterRefusal::Unreadable;
    match mode {
        Mode::First => photo::decode_file(input, target, &|| true).map_err(unreadable),
        Mode::Sharp => photo::sharp_file(input, target, &|| true).map_err(unreadable),
        Mode::Vector | Mode::CompressedVector | Mode::Heif | Mode::Picture => {
            let name = bound_name(mode);
            let bytes = raster::read_open(input, name)?;
            raster::for_name(name, renderer.clone())(&bytes, target).map_err(|reason| {
                eprintln!("flea-gui: the preview worker could not draw a picture: {reason}");
                RasterRefusal::Unreadable
            })
        }
    }
}

/// Writes the frames into a sealed memfd and sends it as `kind`; None when this machine could not, which judges no file.
pub(super) fn send_pixels(output: c_int, frames: &[wire::View], kind: u8) -> Option<()> {
    let layout = wire::layout(frames)?;
    // SAFETY: a NUL-terminated name and known flags; the descriptor is owned by the File at once.
    let raw = unsafe { memfd_create(c"flea-pixels".as_ptr(), MFD_CLOEXEC | MFD_ALLOW_SEALING) };
    if raw < 0 {
        return None;
    }
    let mut memfd = unsafe { File::from_raw_fd(raw) };
    memfd.write_all(&layout).ok()?;
    wire::write_pixels(&memfd, frames, layout.len() as u64)?;
    // SAFETY: fcntl on a descriptor this function owns, with an integer argument.
    if unsafe { fcntl(memfd.as_raw_fd(), F_ADD_SEALS, FROZEN | F_SEAL_SEAL) } != 0 {
        return None;
    }
    fdpass::send(output, &[kind], &[memfd.as_raw_fd()]).ok()
}
