//! A Markdown document's picture in the preview worker: one confined child draws one file at its own size, inside the caps the window asks for.
use super::answer::{sealed, wait};
use super::fdpass;
use super::forkjail;
use super::wire;
use super::worker::{send_frames, DEADLINE};
use crate::g2::doc_preview::markdown::drawn::{draw, Drawn};
use gpui::{RenderImage, SvgRenderer};
use std::ffi::c_int;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

/// A picture file bigger than this is not read.
pub const MAX_FILE_BYTES: u64 = 32 * 1_048_576;
/// The most pixel bytes one picture holds in the window, an animation's frames together.
pub const MAX_HELD_BYTES: u64 = 256 * 1_048_576;
/// The longest side of a picture, in pixels.
pub const MAX_EDGE: u32 = 16_384;
// The largest window scale a picture is drawn for.
const MAX_SCALE: f32 = 8.;
// Past the job's own deadline, the time the worker has to reap the child and answer.
const GRACE: Duration = Duration::from_secs(1);
// The answer's kind; the natural size follows it as two f32s.
const DRAWN: u8 = b'A';

/// What one picture is drawn for: the window's scale, the most pixels a still may have, and whether its name says SVG.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub scale: f32,
    pub pixels: u32,
    pub vector: bool,
}

const ASK_BYTES: usize = 9;

// Sample: a raster at scale 2 inside 16777216 pixels is [b'A', 0, 0, 0, 64, 0, 0, 0, 1].
impl Ask {
    pub fn bytes(self) -> [u8; ASK_BYTES] {
        let mut out = [if self.vector { b'V' } else { b'A' }; ASK_BYTES];
        out[1..5].copy_from_slice(&self.scale.to_le_bytes());
        out[5..].copy_from_slice(&self.pixels.to_le_bytes());
        out
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let [kind, a, b, c, d, rest @ ..]: [u8; ASK_BYTES] = bytes.try_into().ok()?;
        let (scale, pixels) = (f32::from_le_bytes([a, b, c, d]), u32::from_le_bytes(rest));
        let asked = matches!(kind, b'A' | b'V')
            && scale > 0.
            && scale <= MAX_SCALE
            && pixels > 0
            && u64::from(pixels) * 4 <= MAX_HELD_BYTES;
        asked.then_some(Ask {
            scale,
            pixels,
            vector: kind == b'V',
        })
    }
}

/// The confined child's work: read `input`, draw it, and answer with its pixels and its natural size.
pub(super) fn serve(input: File, output: c_int, ask: Ask, svg: &SvgRenderer) -> i32 {
    let mut bytes = Vec::new();
    let read = input.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_FILE_BYTES {
        return forkjail::CHILD_REFUSED;
    }
    let Some((image, natural)) = draw(&bytes, ask.scale, ask.pixels, svg) else {
        return forkjail::CHILD_REFUSED;
    };
    let mut answer = [DRAWN; ASK_BYTES];
    answer[1..5].copy_from_slice(&natural.0.to_le_bytes());
    answer[5..].copy_from_slice(&natural.1.to_le_bytes());
    match wire::views(&image).and_then(|frames| send_frames(output, &frames, &answer)) {
        Some(()) => forkjail::CHILD_OK,
        None => forkjail::CHILD_MACHINE,
    }
}

/// The picture and its natural size, only from a sealed answer inside the caps; None for a refusal, a dead worker or a late one.
pub(super) fn receive(socket: &OwnedFd) -> Option<Drawn> {
    wait(socket, DEADLINE + GRACE)?;
    let message = fdpass::recv(socket.as_raw_fd()).ok()??;
    let ([DRAWN, a, b, c, d, rest @ ..], [memfd]) =
        (message.payload.as_slice(), message.fds.as_slice())
    else {
        return None;
    };
    let natural = (
        f32::from_le_bytes([*a, *b, *c, *d]),
        f32::from_le_bytes(rest.try_into().ok()?),
    );
    let side = |value: f32| value.is_finite() && value >= 1.;
    if !side(natural.0) || !side(natural.1) {
        return None;
    }
    let memfd = sealed(memfd)?;
    // A frame's row in the table is small beside its pixels, so the whole answer is held to the pixels' cap and a little.
    if memfd.metadata().ok()?.len() > MAX_HELD_BYTES + (MAX_HELD_BYTES >> 8) {
        return None;
    }
    let frames = wire::read_frames(&memfd, (MAX_EDGE, MAX_EDGE))?;
    Some((Arc::new(RenderImage::from_frames(frames)), natural))
}

#[cfg(test)]
#[path = "art_tests.rs"]
mod tests;
