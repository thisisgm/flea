use super::{lines::Line, Colour, MAX_BATCH_PIXELS, MIN_PX, ROWS};
use harfrust::{ShapeOptions, Shaper, ShaperData, UnicodeBuffer};
use std::io::Write;
use swash::scale::{outline::Outline, ScaleContext, Scaler};
use swash::zeno::{Mask, Origin, Scratch, Transform};
use swash::{tag_from_bytes, FontRef, Metrics};

#[cfg(test)]
#[path = "raster_tests.rs"]
mod tests;

#[path = "bounds.rs"]
mod bounds;
use bounds::{DrawError, Rect, MAX_AREA};

#[path = "bitmap.rs"]
mod bitmap;

#[path = "packed.rs"]
mod packed;

const MAX_GLYPHS: usize = 256;
const MAX_OUTLINE_POINTS: usize = 8192;
// Equal shares leave room for every row and keep fitting independent of paint order.
pub(super) const ROW_PIXELS: usize = MAX_BATCH_PIXELS / ROWS;

#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Sheet,
    Display,
    Sample,
    Code,
}

pub(super) struct Painter<'a> {
    font: FontRef<'a>,
    shaping_font: harfrust::FontRef<'a>,
    shaping_data: ShaperData,
    metrics: Metrics,
    scale: ScaleContext,
    pub(super) density: f32,
    scratch: Scratch,
}

impl<'a> Painter<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Option<Self> {
        let font = FontRef::from_index(bytes, 0)?;
        let metrics = checked_metrics(font)?;
        let shaping_font = harfrust::FontRef::from_index(bytes, 0).ok()?;
        let shaping_data = ShaperData::new(&shaping_font);
        Some(Self {
            font,
            shaping_font,
            shaping_data,
            metrics,
            scale: ScaleContext::new(),
            density: 1.,
            scratch: Scratch::new(),
        })
    }

    pub(super) fn draw(&mut self, line: &Line<'_>, area_limit: usize) -> Option<Image> {
        self.draw_fitted(line, Surface::Sheet, area_limit.min(ROW_PIXELS))
    }

    pub(super) fn draw_display(&mut self, line: &Line<'_>, area_limit: usize) -> Option<Image> {
        self.draw_fitted(line, Surface::Display, area_limit.min(ROW_PIXELS))
    }

    pub(super) fn draw_sample(&mut self, line: &Line<'_>) -> Option<Image> {
        self.draw_fitted(line, Surface::Sample, ROW_PIXELS)
    }

    fn draw_fitted(
        &mut self,
        line: &Line<'_>,
        surface: Surface,
        area_limit: usize,
    ) -> Option<Image> {
        let mut px = line.px;
        loop {
            match self.draw_at(line, px, surface, area_limit) {
                Ok((image, _, _)) => {
                    return image
                        .rgba
                        .iter()
                        .any(|pixel| pixel[3] != 0)
                        .then_some(image);
                }
                Err(DrawError::TooLarge) if px > MIN_PX => px = smaller(px),
                Err(_) => return None,
            }
        }
    }

    fn draw_at(
        &mut self,
        line: &Line<'_>,
        px: u16,
        surface: Surface,
        area_limit: usize,
    ) -> Result<(Image, Rect, Rect), DrawError> {
        // HarfRust limits substitutions and shaping operations internally. Checking the
        // public buffer length also caps how many outlines we ask Swash to scale.
        let shaper = self.shaping_data.shaper(&self.shaping_font).build();
        let glyphs = shape(&shaper, &line.text, px).ok_or(DrawError::Invalid)?;
        let mut scaler = self.scale.builder(self.font).size(f32::from(px)).build();
        let mut strikes = (surface == Surface::Sample).then(|| bitmap::Strikes::new(self.font));
        let mut outline = Outline::new();
        let [descent, ascent] = if matches!(surface, Surface::Display | Surface::Code) {
            [0.0, 0.0]
        } else {
            let metrics = self.metrics.scale(f32::from(px));
            [metrics.descent.max(0.0), metrics.ascent.max(0.0)]
        };
        let mut bounds = Rect::from_edges(0.0, -descent, 0.0, ascent)?;
        let density = self.density;
        let transform = Transform::scale(density, density);
        let mut masks = Vec::new();
        // Even heavily overlapping masks share the per-line allocation budget.
        let mut remaining = MAX_AREA;
        let mut pen_x = 0.0;
        let mut pen_y = 0.0;
        for (glyph, position) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
            // HarfRust emits glyph 0 for unmapped characters. Leave their advance intact,
            // but never paint .notdef boxes or look up another font.
            if glyph.glyph_id >= u32::from(self.metrics.glyph_count) {
                return Err(DrawError::Invalid);
            }
            let x = pen_x + from_subpixels(position.x_offset);
            let y = pen_y + from_subpixels(position.y_offset);
            let id = glyph.glyph_id as u16;
            let colour = line.ink(glyph.cluster);
            if let Some([left, bottom, right, top]) =
                glyph_edges(&mut scaler, &mut outline, id, x, y)?
            {
                let logical = Rect::from_edges(left, bottom, right, top)?;
                let ink = Rect::from_edges(
                    left * density,
                    bottom * density,
                    right * density,
                    top * density,
                )?;
                let [width, height] = ink.size(MAX_AREA)?;
                let pixels = width as usize * height as usize;
                remaining = remaining.checked_sub(pixels).ok_or(DrawError::TooLarge)?;
                let mut alpha = vec![0; pixels];
                Mask::with_scratch(outline.path(), &mut self.scratch)
                    .origin(Origin::BottomLeft)
                    .transform(Some(transform))
                    .offset((
                        x * density - ink.left as f32,
                        y * density - ink.bottom as f32,
                    ))
                    .size(width, height)
                    .render_into(&mut alpha, None);
                bounds.include(logical);
                masks.push((ink, width as usize, GlyphPixels::Mask(alpha, colour)));
            } else if id != 0
                && let Some(strikes) = &mut strikes
                && let Some(image) = strikes.load(&mut scaler, id, px)?
                && let Some((ink, width, pixels)) =
                    bitmap::place(image, x, y, colour, &mut remaining)?
            {
                bounds.include(ink);
                masks.push((ink, width, pixels));
            }
            pen_x += from_subpixels(position.x_advance);
            pen_y += from_subpixels(position.y_advance);
            if surface != Surface::Code {
                bounds.include(Rect::from_edges(pen_x, pen_y, pen_x, pen_y)?);
            }
        }
        let pixels = bounds.raster(density);
        let [width, height] = pixels.size(area_limit)?;
        let mut rgba = vec![[0; 4]; width as usize * height as usize];
        for (ink, mask_width, glyph) in masks {
            let left = (ink.left - pixels.left) as usize;
            let top = (pixels.top - ink.top) as usize;
            let (data, stride, tint) = match glyph {
                GlyphPixels::Mask(data, colour) => (data, mask_width, Some(colour)),
                GlyphPixels::Rgba(data) => (data, mask_width * 4, None),
            };
            for (row, coverage) in data.chunks_exact(stride).enumerate() {
                let start = (top + row) * width as usize + left;
                let end = start + mask_width;
                let target = &mut rgba[start..end];
                if let Some(colour) = tint {
                    for (pixel, alpha) in target.iter_mut().zip(coverage) {
                        composite(pixel, colour, *alpha);
                    }
                } else {
                    for (pixel, &[r, g, b, alpha]) in
                        target.iter_mut().zip(coverage.as_chunks::<4>().0)
                    {
                        composite(pixel, [r, g, b], alpha);
                    }
                }
            }
        }
        Ok((
            Image {
                width,
                height,
                rgba,
            },
            bounds,
            pixels,
        ))
    }
}

fn smaller(px: u16) -> u16 {
    (px * 3 / 4).max(MIN_PX)
}

enum GlyphPixels {
    Mask(Vec<u8>, Colour),
    Rgba(Vec<u8>),
}

fn checked_metrics(font: FontRef<'_>) -> Option<Metrics> {
    // Swash negates signed descenders when it loads these tables.
    for (tag, offset) in [(b"hhea", 6), (b"vhea", 6), (b"OS/2", 70)] {
        if font
            .table(tag_from_bytes(tag))
            .and_then(|table| table.get(offset..offset + 2))
            == Some(&i16::MIN.to_be_bytes())
        {
            return None;
        }
    }
    let metrics = font.metrics(&[]);
    (metrics.glyph_count > 0 && (16..=16384).contains(&metrics.units_per_em)).then_some(metrics)
}

fn shape(shaper: &Shaper<'_>, text: &str, px: u16) -> Option<harfrust::GlyphBuffer> {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let options = ShapeOptions::new().scale(Some(i32::from(px) * 64));
    let glyphs = shaper.shape(buffer, options);
    (glyphs.len() <= MAX_GLYPHS).then_some(glyphs)
}

fn from_subpixels(value: i32) -> f32 {
    value as f32 / 64.0
}

fn glyph_edges(
    scaler: &mut Scaler<'_>,
    outline: &mut Outline,
    id: u16,
    x: f32,
    y: f32,
) -> Result<Option<[f32; 4]>, DrawError> {
    if id == 0 || !scaler.scale_outline_into(id, outline) || outline.points().is_empty() {
        return Ok(None);
    }
    if outline.points().len() > MAX_OUTLINE_POINTS
        || outline
            .points()
            .iter()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return Err(DrawError::Invalid);
    }
    // Bound the control points, not just the font's table header bbox, before allocating a mask.
    let bounds = outline.bounds();
    Ok(
        (bounds.min.x < bounds.max.x && bounds.min.y < bounds.max.y).then_some([
            bounds.min.x + x,
            bounds.min.y + y,
            bounds.max.x + x,
            bounds.max.y + y,
        ]),
    )
}

fn composite(pixel: &mut [u8; 4], colour: Colour, alpha: u8) {
    if alpha == 0 {
        return;
    }
    let front = u32::from(alpha) * 255;
    let back = u32::from(pixel[3]) * (255 - u32::from(alpha));
    let total = front + back;
    for (component, ink) in pixel[..3].iter_mut().zip(colour) {
        *component =
            ((u32::from(ink) * front + u32::from(*component) * back + total / 2) / total) as u8;
    }
    pixel[3] = ((total + 127) / 255) as u8;
}

pub(super) struct Image {
    width: u32,
    height: u32,
    rgba: Vec<[u8; 4]>,
}

impl Image {
    pub(super) fn transparent() -> Self {
        Self {
            width: 1,
            height: 1,
            rgba: vec![[0; 4]],
        }
    }

    pub(super) fn area(&self) -> usize {
        self.rgba.len()
    }

    pub(super) fn write(&self, output: impl Write) -> Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(output, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(self.rgba.as_flattened())?;
        writer.finish()
    }
}
