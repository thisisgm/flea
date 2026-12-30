//! What the window and the preview worker say to each other: one fixed request, and pixels in a sealed memfd.
use gpui::{ImageFrame, RenderImage};
use image::Delay;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::Arc;

/// Which decode a request asks for; the window picks it from the file's name, the worker never sees the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A photo's first picture at the drawn size: PNG reducers, JPEG through libjpeg-turbo, animations, other codecs.
    First,
    /// A photo at full detail for the sharp replacement.
    Sharp,
    Vector,
    CompressedVector,
    Heif,
    /// TIFF and ICO, through the image crate at the drawn size.
    Picture,
    /// A speculative sharp decode that only accepts still pictures.
    Prefetch,
    /// A DXF drawing rendered through the native CAD rasterizer.
    Dxf,
}

const MODES: [Mode; 8] = [
    Mode::First,
    Mode::Sharp,
    Mode::Vector,
    Mode::CompressedVector,
    Mode::Heif,
    Mode::Picture,
    Mode::Prefetch,
    Mode::Dxf,
];

/// A request is the mode byte and the target's width and height as little-endian u32s.
pub const REQUEST_BYTES: usize = 9;

pub fn request(mode: Mode, (w, h): (u32, u32)) -> [u8; REQUEST_BYTES] {
    let mut bytes = [0; REQUEST_BYTES];
    bytes[0] = MODES.iter().position(|m| *m == mode).unwrap_or(0) as u8;
    bytes[1..5].copy_from_slice(&w.to_le_bytes());
    bytes[5..9].copy_from_slice(&h.to_le_bytes());
    bytes
}

// Sample: Mode::Heif at 640x480 is [4, 128, 2, 0, 0, 224, 1, 0, 0].
/// The request back, or None for a length, mode or size no window sends.
pub fn parse_request(bytes: &[u8]) -> Option<(Mode, (u32, u32))> {
    let bytes: &[u8; REQUEST_BYTES] = bytes.try_into().ok()?;
    let mode = *MODES.get(usize::from(bytes[0]))?;
    let side =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let target = (side(1), side(5));
    let bounded = flea::ui_logic_preview_core::pixels::bounded_raster(target.0, target.1);
    (target.0 > 0 && target.1 > 0 && bounded == target).then_some((mode, target))
}

/// The job's answer message before its verdict: pixels (with the memfd), or a refusal the card can name.
pub const PIXELS: u8 = b'P';
/// First-picture pixels that are also the full-detail answer, because both modes run the same decode for this kind.
pub const PIXELS_FINAL: u8 = b'Z';
pub const TOO_LARGE: u8 = b'T';
/// An animation's first frame alone, sent the moment it decodes; the whole animation follows as chunks.
pub const LEAD: u8 = b'L';
/// The next frames of an animation in one sealed memfd, in order, starting at its first frame.
pub const CHUNK: u8 = b'M';
/// The animation's last chunk was sent: the chunks together are its every frame, and the full-detail answer.
pub const END: u8 = b'E';
/// The child sends a chunk once its frames hold this many pixel bytes, so the window copies while the rest decodes.
pub const CHUNK_BYTES: usize = 2 * 1024 * 1024;

// The memfd starts "FLPX", the frame count, then per frame its width, height and delay in milliseconds as a fraction.
const MAGIC: &[u8; 4] = b"FLPX";
const HEAD_BYTES: usize = 8;
const FRAME_BYTES: usize = 16;
/// The most frames one answer carries, past which the window refuses it unread.
pub const MAX_FRAMES: usize = 4096;
/// The most pixel bytes one picture or one chunk carries, past which the window refuses it unread.
pub const MAX_PIXEL_BYTES: u64 = 1024 * 1024 * 1024;
/// The most memfd bytes one answer spans in all, checked before each copy: what the window will copy, whatever the worker says.
pub const MAX_ANSWER_BYTES: u64 =
    MAX_PIXEL_BYTES + (MAX_FRAMES * (HEAD_BYTES + FRAME_BYTES)) as u64;

/// One frame as the worker writes it: its size, its delay and its BGRA bytes.
pub struct View<'a> {
    pub size: (u32, u32),
    pub delay: Delay,
    pub bytes: &'a [u8],
}

/// The frames of a decoded picture, or None for an image without them.
pub fn views(image: &RenderImage) -> Option<Vec<View<'_>>> {
    (0..image.frame_count())
        .map(|index| {
            let size = image.size(index);
            Some(View {
                size: (size.width.0 as u32, size.height.0 as u32),
                delay: Delay::from_saturating_duration(image.frame_duration(index)),
                bytes: image.as_bytes(index)?,
            })
        })
        .collect()
}

/// The frames of a chunk the worker holds as decoded.
pub fn frame_views(frames: &[ImageFrame]) -> Vec<View<'_>> {
    frames
        .iter()
        .map(|frame| {
            let size = frame.size();
            View {
                size: (size.width.0 as u32, size.height.0 as u32),
                delay: Delay::from_saturating_duration(frame.delay),
                bytes: frame.as_bytes(),
            }
        })
        .collect()
}

/// The bytes the worker writes into the memfd ahead of the frames' pixels.
pub fn layout(frames: &[View]) -> Option<Vec<u8>> {
    let count = frames.len();
    if count == 0 || count > MAX_FRAMES {
        return None;
    }
    let mut out = Vec::with_capacity(HEAD_BYTES + count * FRAME_BYTES);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for frame in frames {
        let (numer, denom) = frame.delay.numer_denom_ms();
        for value in [frame.size.0, frame.size.1, numer, denom] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    Some(out)
}

// Sample: one 4x3 frame at 40 ms is "FLPX" 01000000, then 04000000 03000000 28000000 01000000, then 48 pixel bytes.
/// Reads a sealed answer back into a picture, refusing any size the worker could not honestly have made for `target`.
pub fn read(memfd: &File, target: (u32, u32)) -> Option<Arc<RenderImage>> {
    read_frames(memfd, target).map(|frames| Arc::new(RenderImage::from_frames(frames)))
}

/// Reads a sealed answer or chunk back into its frames, with the checks `read` makes.
pub fn read_frames(memfd: &File, target: (u32, u32)) -> Option<Vec<ImageFrame>> {
    let total = memfd.metadata().ok()?.len();
    let mut head = [0; HEAD_BYTES];
    memfd.read_exact_at(&mut head, 0).ok()?;
    let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if &head[..4] != MAGIC || count == 0 || count > MAX_FRAMES {
        return None;
    }
    let mut table = vec![0; count * FRAME_BYTES];
    memfd.read_exact_at(&mut table, HEAD_BYTES as u64).ok()?;
    let word = |row: &[u8], at: usize| {
        u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]])
    };
    let mut frames = Vec::with_capacity(count);
    let mut sizes = Vec::with_capacity(count);
    let mut pixels: u64 = 0;
    for row in table.as_chunks::<FRAME_BYTES>().0 {
        let (w, h) = (word(row, 0), word(row, 4));
        // Every decode is held inside the request, so a larger frame is a worker that is not ours.
        if w == 0 || h == 0 || w > target.0 || h > target.1 {
            return None;
        }
        pixels += u64::from(w) * u64::from(h) * 4;
        sizes.push((
            w,
            h,
            Delay::from_numer_denom_ms(word(row, 8), word(row, 12).max(1)),
        ));
    }
    let start = (HEAD_BYTES + count * FRAME_BYTES) as u64;
    if pixels > MAX_PIXEL_BYTES || start + pixels != total {
        return None;
    }
    // One thread: four copiers measured no faster here for a 15 MB animation, unlike the worker's writes.
    let mut at = start;
    for (w, h, delay) in sizes {
        let mut bgra = vec![0; w as usize * h as usize * 4];
        memfd.read_exact_at(&mut bgra, at).ok()?;
        at += bgra.len() as u64;
        frames.push(ImageFrame::from_bgra(w, h, bgra, delay.into()).ok()?);
    }
    Some(frames)
}

/// Writes the frames' pixels after their layout, which is already at the start of `memfd`; None when a write failed.
pub fn write_pixels(memfd: &File, frames: &[View], start: u64) -> Option<()> {
    let mut pieces = Vec::new();
    let mut at = start;
    for piece in frames.iter().flat_map(|f| f.bytes.chunks(PIECE_BYTES)) {
        pieces.push((at, piece));
        at += piece.len() as u64;
    }
    memfd.set_len(at).ok()?;
    let write = |group: &[(u64, &[u8])]| {
        group
            .iter()
            .all(|&(at, piece)| memfd.write_all_at(piece, at).is_ok())
    };
    let mut groups = pieces.chunks(pieces.len().div_ceil(WRITERS).max(1));
    let first = groups.next();
    std::thread::scope(|scope| {
        let others: Vec<_> = groups
            .map(|group| {
                std::thread::Builder::new()
                    .stack_size(WRITER_STACK)
                    .spawn_scoped(scope, move || write(group))
            })
            .collect();
        // A writer that could not start is a failed write, never a missing one.
        let here = first.is_none_or(write);
        others.into_iter().fold(here, |ok, other| {
            ok & other.is_ok_and(|h| h.join().unwrap_or(false))
        })
    })
    .then_some(())
}

// Pieces on a few threads measured about 40% faster than one thread for a 15 MB animation's pixels.
const PIECE_BYTES: usize = 1024 * 1024;
const WRITERS: usize = 4;
// Small stacks, as for resize bands: a writer keeps nothing on its stack.
const WRITER_STACK: usize = 256 * 1024;

/// A new image holding a copy of `image`'s frames, so a reused answer never shares a sprite-atlas entry with the first.
pub fn copy(image: &RenderImage) -> Option<Arc<RenderImage>> {
    let frames = (0..image.frame_count())
        .map(|index| {
            let size = image.size(index);
            ImageFrame::from_bgra(
                size.width.0 as u32,
                size.height.0 as u32,
                image.as_bytes(index)?.to_vec(),
                image.frame_duration(index),
            )
            .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Arc::new(RenderImage::from_frames(frames)))
}
