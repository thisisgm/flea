#[path = "freetype_ffi.rs"]
mod ffi;

use super::{DecodedImage, TIER2_INPUT_BYTES};
pub(super) use ffi::FreeTypeLib;
use ffi::{Face, Library};
use std::ffi::{c_long, c_uint};
use std::ptr::null_mut;

const CARD: u32 = 256;
const PIXEL_HEIGHT: u32 = 106;
const BACKGROUND: [u8; 4] = [0x16, 0x18, 0x1d, 255];
const FOREGROUND: [u8; 3] = [0xea, 0xec, 0xef];
const FT_LOAD_RENDER: i32 = 1 << 2;
const MAX_CMAP_ATTEMPTS: usize = 1024;

struct Font<'a> {
    abi: FreeTypeLib,
    library: Library,
    face: Face,
    // FreeType borrows the backing bytes for the lifetime of the face.
    _backing: &'a [u8],
}

impl Drop for Font<'_> {
    fn drop(&mut self) {
        // SAFETY: the face and library are owned by this guard and released in dependency order.
        unsafe {
            if !self.face.is_null() {
                (self.abi.done_face)(self.face);
            }
            (self.abi.done)(self.library);
        }
    }
}

struct Glyph {
    mask: Vec<u8>,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    advance: i32,
}

impl FreeTypeLib {
    pub(super) fn render(self, bytes: &[u8]) -> Option<DecodedImage> {
        if bytes.is_empty() || bytes.len() > TIER2_INPUT_BYTES {
            return None;
        }
        let mut library = null_mut();
        // SAFETY: the ABI and out pointer are valid and init stores a newly owned handle.
        if unsafe { (self.init)(&mut library) } != 0 {
            return None;
        }
        let mut font = Font { abi: self, library, face: null_mut(), _backing: bytes };
        // SAFETY: a live library owns the face created over the guarded byte slice.
        if unsafe { (self.new_face)(library, bytes.as_ptr(), bytes.len() as c_long, 0, &mut font.face) } != 0 {
            return None;
        }
        // SAFETY: the new face is live and private to this job.
        if unsafe { (self.set_pixels)(font.face, 0, PIXEL_HEIGHT) } != 0 {
            return None;
        }
        let glyphs = match (font.latin(b'A'), font.latin(b'a')) {
            (Some(upper), Some(lower)) => vec![upper, lower],
            _ => vec![font.first_renderable()?],
        };
        Some(draw(&glyphs))
    }
}

impl Font<'_> {
    fn latin(&self, letter: u8) -> Option<Glyph> {
        // SAFETY: the face outlives the call and letter is a valid Unicode scalar.
        self.glyph(unsafe { (self.abi.char_index)(self.face, letter.into()) })
    }

    fn first_renderable(&self) -> Option<Glyph> {
        let mut index = 0;
        // SAFETY: the live face owns the cmap and index is a valid output pointer.
        let mut character = unsafe { (self.abi.first_char)(self.face, &mut index) };
        for _ in 0..MAX_CMAP_ATTEMPTS {
            if index == 0 {
                return None;
            }
            if let Some(glyph) = self.glyph(index) {
                return Some(glyph);
            }
            // SAFETY: character came from the same face's cmap and index is a valid output pointer.
            character = unsafe { (self.abi.next_char)(self.face, character, &mut index) };
        }
        None
    }

    fn glyph(&self, index: c_uint) -> Option<Glyph> {
        if index == 0 {
            return None;
        }
        // SAFETY: index came from this live face, and no slot reference is retained across calls.
        if unsafe { (self.abi.load_glyph)(self.face, index, FT_LOAD_RENDER) } != 0 {
            return None;
        }
        // SAFETY: FT_Load_Glyph populated the live face's glyph slot.
        let slot = unsafe { (*self.face).glyph.as_ref()? };
        let bmp = &slot.bitmap;
        let width = bmp.width as usize;
        let height = bmp.rows as usize;
        if bmp.buffer.is_null() || !(1..=CARD as usize).contains(&width)
            || !(1..=CARD as usize).contains(&height)
            || !(-512..=512).contains(&slot.left) || !(-512..=512).contains(&slot.top)
        {
            return None;
        }
        let stride = match bmp.pixel_mode {
            1 => width.div_ceil(8),
            2 if bmp.num_grays > 1 => width,
            _ => return None,
        };
        let pitch = bmp.pitch.unsigned_abs() as usize;
        if pitch < stride {
            return None;
        }
        let mut mask = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = if bmp.pitch < 0 { height - 1 - y } else { y };
            // SAFETY: FreeType owns height rows with pitch bytes per row and stride <= pitch.
            let row = unsafe { std::slice::from_raw_parts(bmp.buffer.add(row * pitch), stride) };
            if bmp.pixel_mode == 1 {
                mask.extend((0..width).map(|x| if row[x / 8] & (128 >> (x % 8)) == 0 { 0 } else { 255 }));
            } else {
                let max = u32::from(bmp.num_grays - 1);
                mask.extend(row.iter().map(|&n| (u32::from(n) * 255 / max).min(255) as u8));
            }
        }
        Some(Glyph {
            mask,
            left: slot.left,
            top: slot.top,
            width: width as i32,
            height: height as i32,
            advance: (slot.advance[0] / 64).clamp(0, i64::from(CARD)) as i32,
        })
    }
}

fn draw(glyphs: &[Glyph]) -> DecodedImage {
    let side = CARD as i32;
    let mut pixels = BACKGROUND.repeat((CARD * CARD) as usize);
    let mut pen = 0;
    let (mut left, mut right, mut top, mut bottom) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for glyph in glyphs {
        left = left.min(pen + glyph.left);
        right = right.max(pen + glyph.left + glyph.width);
        top = top.min(-glyph.top);
        bottom = bottom.max(-glyph.top + glyph.height);
        pen += glyph.advance;
    }
    let mut origin_x = (side - left - right) / 2;
    let origin_y = (side - top - bottom) / 2;
    for glyph in glyphs {
        for (offset, &alpha) in glyph.mask.iter().enumerate() {
            let x = origin_x + glyph.left + offset as i32 % glyph.width;
            let y = origin_y - glyph.top + offset as i32 / glyph.width;
            if (0..side).contains(&x) && (0..side).contains(&y) {
                let at = ((y * side + x) * 4) as usize;
                for (channel, &fg) in pixels[at..at + 3].iter_mut().zip(&FOREGROUND) {
                    let alpha = u16::from(alpha);
                    *channel = ((u16::from(fg) * alpha + u16::from(*channel) * (255 - alpha) + 127) / 255) as u8;
                }
            }
        }
        origin_x += glyph.advance;
    }
    DecodedImage {
        pixels, width: CARD, height: CARD, source_width: CARD, source_height: CARD, channels: 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_freetype_renders_a_specimen() {
        if !super::super::soname_present(ffi::SONAME) {
            return;
        }
        let lib = FreeTypeLib::load().expect("installed FreeType symbols");
        assert!(lib.render(b"broken").is_none());
        let font = include_bytes!("../../../crates/flea-gui/tests/fonts/JetBrainsMono-Regular.ttf");
        let card = lib.render(font).expect("font specimen");
        assert_eq!((card.width, card.height), (256, 256));
        assert_eq!(&card.pixels[..4], &BACKGROUND);
        assert!(card.pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[..3] == FOREGROUND));
    }
}
