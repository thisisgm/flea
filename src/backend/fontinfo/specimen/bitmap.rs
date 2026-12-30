//! Embedded strikes are only used by the three-row sample worker.
use super::{Colour, DrawError, GlyphPixels, Rect, MAX_AREA};
use swash::scale::image::{Content, Image};
use swash::scale::{Scaler, StrikeWith};
use swash::FontRef;

const MAX_STRIKES: usize = 64;
const MAX_BITMAPS: usize = 64;
const MAX_BITMAP_PX: u16 = 128;

pub(super) struct Strikes {
    color: bool,
    alpha: bool,
    left: usize,
}

impl Strikes {
    pub(super) fn new(font: FontRef<'_>) -> Self {
        Self {
            color: (1..=MAX_STRIKES).contains(&font.color_strikes().len()),
            alpha: (1..=MAX_STRIKES).contains(&font.alpha_strikes().len()),
            left: MAX_BITMAPS,
        }
    }

    pub(super) fn load(
        &mut self,
        scaler: &mut Scaler<'_>,
        id: u16,
        px: u16,
    ) -> Result<Option<Image>, DrawError> {
        if !self.color && !self.alpha {
            return Ok(None);
        }
        if px > MAX_BITMAP_PX {
            return Err(DrawError::TooLarge);
        }
        self.left = self.left.checked_sub(1).ok_or(DrawError::Invalid)?;
        // Swash decodes and rescales before exposing an image. The worker's CPU
        // and address-space limits also cover allocations inside that decoder.
        let mut image = Image::new();
        let loaded = (self.color
            && scaler.scale_color_bitmap_into(id, StrikeWith::BestFit, &mut image))
            || (self.alpha && scaler.scale_bitmap_into(id, StrikeWith::BestFit, &mut image));
        Ok(loaded.then_some(image))
    }
}

pub(super) fn place(
    image: Image,
    x: f32,
    y: f32,
    colour: Colour,
    remaining: &mut usize,
) -> Result<Option<(Rect, usize, GlyphPixels)>, DrawError> {
    let p = image.placement;
    if p.width == 0 || p.height == 0 {
        return Ok(None);
    }
    let left = x.round() + p.left as f32;
    let top = y.round() + p.top as f32;
    let ink = Rect::from_edges(left, top - p.height as f32, left + p.width as f32, top)?;
    let [width, height] = ink.size(MAX_AREA)?;
    let pixels = width as usize * height as usize;
    let channels = match image.content {
        Content::Mask => 1,
        Content::Color => 4,
        Content::SubpixelMask => return Err(DrawError::Invalid),
    };
    if image.data.len() != pixels * channels {
        return Err(DrawError::Invalid);
    }
    *remaining = remaining.checked_sub(pixels).ok_or(DrawError::TooLarge)?;
    let data = if channels == 4 {
        GlyphPixels::Rgba(image.data)
    } else {
        GlyphPixels::Mask(image.data, colour)
    };
    Ok(Some((ink, width as usize, data)))
}
