//! Where a decoded picture sits in its box, and the size a decoder is asked for.
use super::frame::{MAX_HEIGHT, MAX_WIDTH};

/// A picture fitted inside a box without cropping, centred: x, y, width, height.
pub fn fit(width: f32, height: f32, box_w: f32, box_h: f32) -> [f32; 4] {
    if width <= 0. || height <= 0. || box_w <= 0. || box_h <= 0. {
        return [0., 0., 0., 0.];
    }
    let scale = (box_w / width).min(box_h / height);
    let (w, h) = (width * scale, height * scale);
    [(box_w - w) / 2., (box_h - h) / 2., w, h]
}

/// The decoded size for a box: the clip's own rounded up to even pixels when that fits, else shrunk and rounded down to even ones, so it never passes the box's device pixels or the wire's bounds.
pub fn decode_size(width: u32, height: u32, box_w: u32, box_h: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let even = |side: u64| ((side & !1) as u32).max(2);
    let limit_w = even(box_w.min(MAX_WIDTH).into());
    let limit_h = even(box_h.min(MAX_HEIGHT).into());
    if width <= limit_w && height <= limit_h {
        return (width.next_multiple_of(2), height.next_multiple_of(2));
    }
    let (w, h) = (u64::from(width), u64::from(height));
    let (room_w, room_h) = (u64::from(limit_w), u64::from(limit_h));
    if w * room_h >= h * room_w {
        (limit_w, even(h * room_w / w))
    } else {
        (even(w * room_h / h), limit_h)
    }
}

/// Even rounding leaves one device pixel of a slot at most, and the slot's own snapped edges one more.
const SLOT_SLACK: u32 = 2;

/// Where a frame decoded for its slot starts, both in device pixels: centred on whole pixels at its own size. None for a frame that must scale to fit.
pub fn whole_pixels(frame: (u32, u32), slot: (u32, u32)) -> Option<(u32, u32)> {
    let (w, h) = (slot.0.checked_sub(frame.0)?, slot.1.checked_sub(frame.1)?);
    (w.min(h) <= SLOT_SLACK).then_some((w / 2, h / 2))
}
