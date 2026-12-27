//! A single set of dimensions for the palette card and its scroll viewport.
use super::{fit, SheetView, CLAMP, PAD};
use crate::g2::settings_pages::geometry::Scale;
use gpui::Window;

const WIDTH: f32 = 540.;
const MAX_HEIGHT: f32 = 460.;
pub(super) const TOP_PAD: f32 = 12.;
pub(super) const BOTTOM_PAD: f32 = 10.;
pub(super) const STACK: f32 = 8.;
// The card's 1px frame supplies the first pixel of the shared 16px grid.
pub(super) const INSET: f32 = PAD - 1.;

pub(in crate::g2::settings_pages) fn heading_height(index: usize) -> f32 {
    if index == 0 {
        20.
    } else {
        28.
    }
}

pub(super) fn scaled_heading(index: usize, scale: f32) -> f32 {
    (heading_height(index) * scale).round()
}

pub(super) struct Layout {
    pub card: (f32, f32, f32, f32),
    pub body: f32,
    pub scroll_limit: f32,
    pub selected: Option<(f32, f32)>,
    pub title: f32,
    pub row: f32,
    pub heading_scale: f32,
    pub field: Scale,
}

impl SheetView {
    pub(super) fn palette_layout(&self, window: &Window) -> Layout {
        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let caption = f32::from(self.typeface.caption);
        let heading_scale = fit::text_scale(&self.typeface).max(1.);
        let growth = heading_scale - 1.;
        let field = Scale::at(&self.typeface);
        let title = (caption + 8.).max(20.);
        let row = (caption + 16.).max(32.);
        let chrome = 2. + TOP_PAD + BOTTOM_PAD + title + 1. + field.search_height() + 3. * STACK;
        let card_w = (WIDTH + 100. * growth)
            .round()
            .min(width - 2. * CLAMP)
            .max(0.);
        // Keep the search field at one height as the result set changes.
        let top = (height * 0.12)
            .round()
            .clamp(CLAMP, (height - CLAMP - chrome - row).max(CLAMP));
        let limit = ((MAX_HEIGHT * (1. + growth)).round()).min(height - top - CLAMP);
        let available = (limit - chrome).max(0.);
        let mut content = 0.;
        let mut body = 0.;
        let mut selected = None;
        for index in 0..self.sheet.ranked.len() {
            let start = content;
            if self.sheet.palette_head(index).is_some() {
                content += scaled_heading(index, heading_scale);
            }
            content += row;
            if index == self.sheet.cursor {
                selected = Some((start, content));
            }
            if content <= available {
                body = content;
            }
        }
        let content = content.max(row);
        // A very short window still shows whatever fits when even the first slot is too tall.
        if body == 0. {
            body = content.min(available.min(row));
        }
        let card_h = (chrome + body).min(limit).max(0.);
        Layout {
            card: (((width - card_w) / 2.).round(), top, card_w, card_h),
            body,
            scroll_limit: (content - body).max(0.),
            selected,
            title,
            row,
            heading_scale,
            field,
        }
    }
}
