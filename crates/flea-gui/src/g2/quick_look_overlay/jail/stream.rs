//! An animation leaves the worker's child as it decodes: its first frame at once as a lead, then every frame in sealed chunks.
use super::wire::{self, Mode};
use super::worker::send_pixels;
use super::{fdpass, forkjail};
use crate::g2::quick_look_overlay::{photo, photo_frames};
use std::ffi::c_int;
use std::fs::File;
use std::sync::mpsc;

// Frames the decoder may run ahead of the writer: a few chunks' worth, so neither waits on the other.
const AHEAD: usize = 16;
// The writer keeps nothing on its stack.
const WRITER_STACK: usize = 256 * 1024;

/// Streams an animated GIF or WebP to `output` and returns the child's exit code, or None for any other picture.
pub(super) fn animation(
    input: &mut File,
    mode: Mode,
    target: (u32, u32),
    output: c_int,
) -> Option<i32> {
    let format = photo::animation_format(input)?;
    let file = input.try_clone().ok()?;
    let (frames, decoded) = mpsc::sync_channel::<image::Frame>(AHEAD);
    let (animated, sent) = std::thread::scope(|scope| {
        let writer = std::thread::Builder::new()
            .stack_size(WRITER_STACK)
            .spawn_scoped(scope, move || write(decoded, mode == Mode::First, output));
        let animated = photo_frames::each_frame(file, format, target, &|| true, &mut |frame| {
            frames.send(frame).is_ok()
        });
        drop(frames);
        (animated, writer.ok().and_then(|writer| writer.join().ok()))
    });
    match (animated, sent) {
        // A still WebP decodes as a picture, and nothing was sent for it.
        (Ok(false), Some(Some(0))) => None,
        (Ok(true), Some(Some(count))) if count > 0 => Some(forkjail::CHILD_OK),
        (Ok(true) | Err(()), Some(Some(0))) => Some(forkjail::CHILD_REFUSED),
        _ => Some(forkjail::CHILD_MACHINE),
    }
}

// Sends the lead when asked, each chunk once it holds CHUNK_BYTES, then the rest and END; the count of frames, or None when a send failed.
fn write(decoded: mpsc::Receiver<image::Frame>, lead: bool, output: c_int) -> Option<usize> {
    let mut chunk: Vec<image::Frame> = Vec::new();
    let (mut bytes, mut count) = (0, 0);
    for frame in decoded {
        if lead && count == 0 {
            send_pixels(
                output,
                &wire::frame_views(std::slice::from_ref(&frame)),
                wire::LEAD,
            )?;
        }
        bytes += frame.buffer().as_raw().len();
        count += 1;
        chunk.push(frame);
        if bytes >= wire::CHUNK_BYTES {
            send_pixels(output, &wire::frame_views(&chunk), wire::CHUNK)?;
            chunk.clear();
            bytes = 0;
        }
    }
    if count > 0 {
        if !chunk.is_empty() {
            send_pixels(output, &wire::frame_views(&chunk), wire::CHUNK)?;
        }
        fdpass::send(output, &[wire::END], &[]).ok()?;
    }
    Some(count)
}
