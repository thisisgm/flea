//! Fit the three variants as one image, with the same pen origin and baseline in each cell.
use super::bounds::MAX_HEIGHT;
use super::{smaller, DrawError, Image, Line, Painter, Rect, Surface, MIN_PX};
use flea::ui_logic_doc_preview::font::CODE_LINES;

const CODE_PIXELS: usize = 1024 * 1024;
const LEADING_PERCENT: i32 = 30;
// Each cell needs at least one em plus leading before any font-specific overshoot.
const MAX_CELL_PX: u16 = (MAX_HEIGHT / CODE_LINES as i32 * 100 / (100 + LEADING_PERCENT)) as u16;

impl Painter<'_> {
    pub(in super::super) fn draw_code(
        &mut self,
        lines: &[Line<'_>; CODE_LINES],
        requested_size: Option<u16>,
    ) -> Option<Image> {
        let mut px = requested_size.unwrap_or(lines[0].px).min(MAX_CELL_PX);
        loop {
            match self.pack_at(lines, px) {
                Ok(image) => return Some(image),
                Err(DrawError::TooLarge) if px > MIN_PX => px = smaller(px),
                Err(_) => return None,
            }
        }
    }

    fn pack_at(&mut self, lines: &[Line<'_>; CODE_LINES], px: u16) -> Result<Image, DrawError> {
        let mut rows = Vec::with_capacity(CODE_LINES);
        // Include the pen origin so leading spaces survive the crop on indented lines.
        let mut extent = Rect::from_edges(0.0, 0.0, 0.0, 0.0)?;
        for line in lines {
            if line.text.is_empty() {
                rows.push(None);
                continue;
            }
            let (image, logical, bounds) = self.draw_at(line, px, Surface::Code, CODE_PIXELS)?;
            if image.rgba.iter().any(|pixel| pixel[3] != 0) {
                extent.include(logical);
                rows.push(Some((image, bounds)));
            } else {
                rows.push(None);
            }
        }
        if rows.iter().all(Option::is_none) {
            return Err(DrawError::Invalid);
        }
        let content_height = extent.top - extent.bottom;
        let px = i32::from(px);
        let leading = ((px * LEADING_PERCENT + 99) / 100).max(2);
        let cell = content_height.max(px) + leading;
        let device = |value| (value as f32 * self.density).round() as i32;
        let layout = Rect {
            top: cell * CODE_LINES as i32,
            bottom: 0,
            ..extent
        }
        .raster(self.density);
        // The cells already have leading. Only the horizontal edges need padding.
        let layout = Rect {
            top: layout.top - 1,
            bottom: layout.bottom + 1,
            ..layout
        };
        let [width, height] = layout.size(CODE_PIXELS)?;
        let mut rgba = vec![[0; 4]; width as usize * height as usize];
        let padding_top = (cell - content_height) / 2;
        for (cell_index, row) in rows.into_iter().enumerate() {
            let Some((image, bounds)) = row else {
                continue;
            };
            let left = (bounds.left - layout.left) as usize;
            // Fractional density can round the last cell's border a pixel past the sheet.
            let max_top = height.checked_sub(image.height).ok_or(DrawError::Invalid)? as i32;
            let top = (device(cell_index as i32 * cell + padding_top) + device(extent.top)
                - bounds.top)
                .clamp(0, max_top) as usize;
            let span = (image.width as usize).min(width as usize - left);
            for (y, source) in image.rgba.chunks_exact(image.width as usize).enumerate() {
                let dest = (top + y) * width as usize + left;
                let target = rgba.get_mut(dest..dest + span).ok_or(DrawError::Invalid)?;
                target.copy_from_slice(&source[..span]);
            }
        }
        Ok(Image {
            width,
            height,
            rgba,
        })
    }
}
