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
            let (image, bounds) = self.draw_at(line, px, Surface::Code, CODE_PIXELS)?;
            if let Some(ink) = ink_extent(&image, bounds) {
                extent.include(ink);
                rows.push(Some((image, bounds, ink)));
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
        let layout = Rect {
            left: extent.left - 1,
            right: extent.right + 1,
            top: cell * CODE_LINES as i32,
            bottom: 0,
        };
        let [width, height] = layout.size(CODE_PIXELS)?;
        let mut rgba = vec![[0; 4]; width as usize * height as usize];
        let padding_top = (cell - content_height) / 2;
        for (cell_index, row) in rows.into_iter().enumerate() {
            let Some((image, bounds, ink)) = row else {
                continue;
            };
            let left = (ink.left - layout.left) as usize;
            let top = cell_index * cell as usize + (extent.top - ink.top + padding_top) as usize;
            let source_left = (ink.left - bounds.left) as usize;
            let source_top = (bounds.top - ink.top) as usize;
            let span = (ink.right - ink.left) as usize;
            for y in 0..(ink.top - ink.bottom) as usize {
                let source = (source_top + y) * image.width as usize + source_left;
                let dest = (top + y) * width as usize + left;
                rgba[dest..dest + span].copy_from_slice(&image.rgba[source..source + span]);
            }
        }
        Ok(Image {
            width,
            height,
            rgba,
        })
    }
}

fn ink_extent(image: &Image, bounds: Rect) -> Option<Rect> {
    let mut extent: Option<Rect> = None;
    for (y, row) in image.rgba.chunks_exact(image.width as usize).enumerate() {
        let Some(left) = row.iter().position(|pixel| pixel[3] != 0) else {
            continue;
        };
        let right = row.iter().rposition(|pixel| pixel[3] != 0)?;
        let top = bounds.top - y as i32;
        let ink = Rect {
            left: bounds.left + left as i32,
            right: bounds.left + right as i32 + 1,
            top,
            bottom: top - 1,
        };
        extent.get_or_insert(ink).include(ink);
    }
    extent
}
