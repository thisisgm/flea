//! A cap's legends: their sizes, and where a shifted legend and its base stand inside the borders.
use super::{clickable, CAP_GAP};
use flea::ui_logic_settings_pages::sheet_keyboard::Face;
use gpui::{div, prelude::*, px, Div, FontWeight, SharedString};

/// A cap's border, on every side it has.
pub(super) const BORDER: f32 = 1.;
/// The clear row kept above and below a pair of legends, and the lip a bound cap draws along its foot.
pub(super) const CLEAR: f32 = 1.;
pub(super) const LIP: f32 = 1.;

/// The height inside a cap's borders.
pub(super) fn inner_height(unit: f32) -> f32 {
    unit - CAP_GAP - 2. * BORDER
}

/// The width of four letters over their type size, the longest name a one-unit cap carries.
const NAME_EM: f32 = 4. * 0.62;

/// Every named key wears the size four letters take on a one-unit cap, so F1, DEL and HOME read as one line of type.
/// Its floor follows the user's text size and yields where four letters would crowd the border.
pub(super) fn legend_size(legend: &str, unit: f32, scale: f32) -> f32 {
    if legend.chars().count() <= 1 {
        return (unit * 0.34).max(10. * scale);
    }
    let room = unit - CAP_GAP - 2. * unit * 0.14;
    let inside = unit - CAP_GAP - 2. * BORDER;
    let floor = (7.5 * scale).min(inside * 0.8 / NAME_EM);
    (unit * 0.25).min(room / NAME_EM).max(floor)
}

/// A shifted legend over its base: two type sizes, the gap between their em boxes, and the pair's top in the cap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stack {
    pub(super) shifted: f32,
    pub(super) gap: f32,
    pub(super) base: f32,
    pub(super) top: f32,
}

/// The whole-pixel line box a type size stands in; a size a rounding error over a whole pixel keeps that pixel.
pub(super) fn line_box(size: f32) -> f32 {
    (size - 1e-3).ceil()
}

/// Brackets and slashes ink their whole em box, and hinting gives a small one a row more, so the two boxes and their
/// gap share what the cap has inside its clear rows, one of them spare for that row, and its lip.
pub(super) fn stack(unit: f32, scale: f32) -> Stack {
    let inner = inner_height(unit);
    let gap = (unit * 0.07).round().max(1.);
    let room = inner - LIP - 3. * CLEAR - gap;
    // Whole sizes: hinting rounds a fractional one up a row, into the clear rows.
    let shifted = (unit * 0.22).max(8. * scale).min(room * 7. / 16.).floor();
    let base = (unit * 0.30).max(10. * scale).min(room - shifted).floor();
    // Whole-pixel boxes: a baseline rounds once, never against its neighbour's. An odd spare pixel goes above the
    // pair, unless that would put the base on the lip.
    let spare = inner - line_box(shifted) - gap - line_box(base);
    let lowest = (spare - LIP - CLEAR).max((spare / 2.).floor());
    let top = (spare / 2.).round().min(lowest);
    Stack {
        shifted,
        gap,
        base,
        top,
    }
}

pub(super) fn legend_style(face: &Face, unit: f32, scale: f32) -> (f32, Option<FontWeight>) {
    // Both corners inherit one font, including when a layer changes the cap's role.
    if !face.shifted.is_empty() {
        return (stack(unit, scale).base, Some(FontWeight::MEDIUM));
    }
    let size = legend_size(&face.legend, unit, scale);
    let weight = clickable(face).then_some(FontWeight::MEDIUM);
    (size, weight)
}

/// A legend centered on its line box, which spans the cap between its borders.
pub(super) fn legend_line(top: f32, height: f32, size: f32, text: &str) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(top))
        .h(px(height))
        .text_size(px(size))
        .line_height(px(height))
        .child(SharedString::from(text.to_owned()))
}

#[cfg(test)]
#[path = "legend_ink_tests.rs"]
mod tests;
