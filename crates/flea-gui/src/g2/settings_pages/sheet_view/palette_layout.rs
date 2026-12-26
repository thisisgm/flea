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

pub(super) struct Layout {
    pub card: (f32, f32, f32, f32),
    pub body: f32,
    pub scroll_limit: f32,
    pub title: f32,
    pub row: f32,
    pub field: Scale,
}

impl SheetView {
    pub(super) fn palette_layout(&self, window: &Window) -> Layout {
        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let caption = f32::from(self.typeface.caption);
        let growth = (fit::text_scale(&self.typeface) - 1.).max(0.);
        let field = Scale::at(&self.typeface);
        let title = (caption + 8.).max(20.);
        let row = (caption + 16.).max(32.);
        let chrome = 2. + TOP_PAD + BOTTOM_PAD + title + 1. + field.search_height() + 3. * STACK;
        let count = self.sheet.ranked.len();
        let content = (count as f32 * row + self.sheet.headed(count)).max(row);
        let card_w = (WIDTH + 100. * growth)
            .round()
            .min(width - 2. * CLAMP)
            .max(0.);
        // Keep the search field at one height as the result set changes.
        let top = (height * 0.12)
            .round()
            .clamp(CLAMP, (height - CLAMP - chrome - row).max(CLAMP));
        let limit = ((MAX_HEIGHT * (1. + growth)).round()).min(height - top - CLAMP);
        let body = content.min(limit - chrome).max(0.);
        let card_h = (chrome + body).min(limit).max(0.);
        Layout {
            card: (((width - card_w) / 2.).round(), top, card_w, card_h),
            body,
            scroll_limit: (content - body).max(0.),
            title,
            row,
            field,
        }
    }
}
