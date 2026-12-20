//! Quick Look decodes every picture in flea-gui's bubblewrapped preview worker, one confined child per picture, and an animation streams in sealed chunks.
mod answer;
#[cfg(test)]
mod answer_tests;
#[cfg(not(test))]
mod client;
mod rest;
mod stream;
pub(crate) mod turbo;
pub mod wire;
#[cfg(test)]
mod wire_tests;
pub mod worker;

use super::photo::regfile;
use super::RasterRefusal;
use flea::{fdpass, forkjail};
use gpui::RenderImage;
use std::path::Path;
use std::sync::Arc;
pub use wire::Mode;

// The file version and drawn size a final answer is for.
type Answered = (super::photo_source::Identity, (u32, u32));

/// Lets go of every finished animation whose lead the window no longer shows.
pub(crate) fn release_rests() {
    rest::prune();
}

impl Mode {
    /// The host-decoded mode a file's name types: vector, compressed vector, HEIF container, or TIFF and ICO.
    pub fn host(path: &Path) -> Self {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        use flea::ui_logic_preview_core::pixels::{
            is_compressed_vector, is_dxf_name, is_heif_name, is_vector_name,
        };
        if is_compressed_vector(name) {
            Mode::CompressedVector
        } else if is_vector_name(name) {
            Mode::Vector
        } else if is_dxf_name(name) {
            Mode::Dxf
        } else if is_heif_name(name) {
            Mode::Heif
        } else {
            Mode::Picture
        }
    }
}

/// Runs the worker when the process was started as one.
pub fn dispatch(args: &[String]) -> Option<i32> {
    (args.first().map(String::as_str) == Some(worker::FLAG)).then(worker::run)
}

/// Names the executable the window starts as its worker; integration tests name the built flea-gui.
pub fn use_worker(executable: std::path::PathBuf) {
    #[cfg(not(test))]
    client::use_worker(executable);
    #[cfg(test)]
    let _ = executable;
}

/// Starts the worker ahead of the first picture, off the thread that asks.
pub fn warm() {
    #[cfg(not(test))]
    client::warm();
    #[cfg(test)]
    WARM_CALLS.with(|calls| calls.set(calls.get() + 1));
}

#[cfg(test)]
thread_local! {
    static WARM_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn warm_calls() -> usize {
    WARM_CALLS.with(std::cell::Cell::get)
}

/// How many jobs the calling thread has handed the worker; integration tests read it to prove a reuse.
#[cfg(not(test))]
pub use client::sent_here;

/// `path` decoded by `mode` at `target` in the worker; `current` going false abandons the decode.
pub fn decode(
    path: &Path,
    target: (u32, u32),
    mode: Mode,
    current: &dyn Fn() -> bool,
) -> Result<Arc<RenderImage>, RasterRefusal> {
    #[cfg(not(test))]
    let image = client::decode(path, target, mode, current);
    // Unit tests judge the decoders themselves, in process; the jail has its own integration tests.
    #[cfg(test)]
    let image = {
        let _ = current;
        let file = regfile::open_regular(path).ok_or(RasterRefusal::Unreadable)?;
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        let image = worker::decode_open(file.into_inner(), mode, target, &renderer)?;
        // Match the first answer of a streamed GIF or WebP without starting a jailed worker.
        if mode == Mode::First
            && image.frame_count() > 1
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("gif") || ext.eq_ignore_ascii_case("webp")
                })
        {
            let size = image.size(0);
            RenderImage::from_bgra(
                size.width.0 as u32,
                size.height.0 as u32,
                image.as_bytes(0).unwrap().to_vec(),
            )
            .map(Arc::new)
            .ok_or(RasterRefusal::Unreadable)
        } else {
            Ok(image)
        }
    };
    if image.is_ok() && matches!(mode, Mode::First | Mode::Sharp | Mode::Prefetch) {
        crate::preview_quality::reuse::decoded(path);
    }
    image
}
