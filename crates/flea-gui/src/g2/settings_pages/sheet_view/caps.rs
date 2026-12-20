//! Draws the keyboard's caps with the theme's inks: each cap a role at an alpha.
use super::super::{fit, SheetView};
use super::{keyboard_height, keyboard_width, CAP_GAP, ROW_GAP, TRAY_PAD};
use crate::g2::settings_pages::seams::Ink;
use crate::leaf::Painted;
use crate::locale_geometry::{unmirrored, Unmirrored};
use crate::palette::{color, on_ground};
use flea::keys::physical::{Cap, Part};
use flea::ui_logic_settings_pages::sheet_keyboard::{Face, Look};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, Hsla, SharedString, Window};

/// A cap rounds at half the compositor's corner, as Flea's other small controls do: square where windows are square.
fn radius(corner: f32) -> f32 {
    corner / 2.
}

/// A row's top: the function row at the band's top, the main block below the function row's gap.
fn row_top(row: u8, unit: f32) -> f32 {
    if row == 0 {
        0.
    } else {
        f32::from(row) * unit + ROW_GAP
    }
}

/// A cap's left edge and width, snapped edge by edge: caps that end on the same unit share one pixel edge at any
/// unit, so ISO Enter's two pieces keep one straight right side.
fn span(x: f32, w: f32, unit: f32) -> (f32, f32) {
    let left = (x * unit).round();
    let right = ((x + w) * unit).round() - CAP_GAP;
    (left, right - left)
}

#[derive(Clone, Copy)]
struct Inks {
    edge: Hsla,
    fill: Hsla,
    lip: Hsla,
    text: Hsla,
    shifted: Hsla,
    width: f32,
}

fn clickable(face: &Face) -> bool {
    face.holds != 0 || !flea::keys::physical::inert(&face.cap)
}

fn tray(ink: &Ink) -> Hsla {
    ink.surface.blend(ink.foreground.opacity(0.035))
}

fn inks(look: Look, ink: &Ink) -> Inks {
    let base = tray(ink);
    let bg = color(base).quantized();
    let light = bg.luminance() > 0.5;
    let fill = match look {
        Look::Lit => ink.accent,
        Look::Custom => base.blend(ink.accent.opacity(0.20)),
        Look::Bound if light => {
            let mut raised = ink.surface;
            raised.l += (1. - raised.l) * 0.8;
            raised
        }
        Look::Bound => base.blend(ink.foreground.opacity(0.11)),
        Look::Faint => base,
    };
    let ground = color(fill).quantized();
    let edge = match look {
        Look::Lit | Look::Custom => ink.accent,
        Look::Bound => on_ground(base, bg, 1.65),
        Look::Faint => on_ground(base, bg, 1.18),
    };
    let text = match look {
        Look::Lit => on_ground(ink.surface, ground, 4.7),
        Look::Faint => on_ground(base, bg, 4.6),
        Look::Bound => on_ground(ink.foreground, ground, if light { 12.0 } else { 9.5 }),
        Look::Custom => on_ground(ink.foreground, ground, 7.1),
    };
    let shifted = on_ground(fill.blend(text.opacity(0.68)), ground, 4.5);
    let lip = if light {
        ink.foreground.opacity(0.14)
    } else {
        ink.background.opacity(0.45)
    };
    Inks {
        edge,
        fill,
        lip,
        text,
        shifted,
        width: 1.,
    }
}

/// Named keys shrink to fit their cap while keeping a floor tied to the user's text size.
fn legend_size(legend: &str, width: f32, unit: f32, scale: f32) -> f32 {
    let chars = legend.chars().count() as f32;
    if chars <= 1. {
        return (unit * 0.34).max(10. * scale);
    }
    let room = width * unit - CAP_GAP - 2. * unit * 0.14;
    (unit * 0.25).min(room / (chars * 0.62)).max(7.5 * scale)
}

fn shifted_size(unit: f32, scale: f32) -> f32 {
    (unit * 0.22).max(8. * scale)
}

fn legend_style(face: &Face, unit: f32, scale: f32) -> (f32, Option<FontWeight>) {
    // Both corners inherit one font, including when a layer changes the cap's role.
    if !face.shifted.is_empty() {
        return ((unit * 0.30).max(10. * scale), Some(FontWeight::MEDIUM));
    }
    let size = legend_size(&face.legend, face.cap.w, unit, scale);
    let weight = clickable(face).then_some(FontWeight::MEDIUM);
    (size, weight)
}

/// One cap as its look draws it: its surface, legend, and shifted legend stacked above.
fn cap(face: &Face, look: Look, unit: f32, scale: f32, corner: f32, paint: Inks) -> Div {
    let cap = &face.cap;
    let round = px(radius(corner));
    let Inks {
        edge,
        fill,
        lip,
        text,
        shifted: shifted_text,
        width,
    } = paint;
    let top = row_top(cap.row, unit);
    let (left, wide) = span(cap.x, cap.w, unit);
    let (size, weight) = legend_style(face, unit, scale);
    let mut key = div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(wide))
        .h(px(unit - CAP_GAP))
        .flex()
        .items_center()
        .justify_center()
        .bg(fill)
        .border_color(edge)
        .text_color(text)
        .when_some(weight, |key, weight| key.font_weight(weight))
        .text_size(px(size))
        .line_height(px(size + 2.))
        .whitespace_nowrap()
        .overflow_hidden()
        .debug_selector({
            let id = cap.id;
            move || format!("sheet-cap-{id}")
        });
    if face.shifted.is_empty() {
        // Monospace glyphs carry a trailing right sidebearing; 1px left inset keeps centered labels optically symmetric.
        key = key
            .pl(px(1.))
            .child(SharedString::from(face.legend.clone()));
    } else {
        let shifted = shifted_size(unit, scale);
        key = key
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_color(shifted_text)
                    .text_size(px(shifted))
                    .line_height(px(shifted))
                    .font_weight(FontWeight::NORMAL)
                    .child(SharedString::from(face.shifted.clone())),
            )
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_size(px(size))
                    .line_height(px(size))
                    .font_weight(FontWeight::MEDIUM)
                    .child(SharedString::from(face.legend.clone())),
            );
    }
    key = match cap.part {
        Part::Whole => key.border(px(width)).rounded(round),
        // ISO Enter's top is a whole cap of its row, so its bottom edge is the step, level with the row's other caps.
        Part::EnterTop => key.border(px(width)).rounded_t(round),
        // The foot keeps its row's top and height, so its bottom snaps onto the row's line as every cap's does; `join`
        // carries it up to the step.
        Part::EnterFoot => key
            .border_b(px(width))
            .border_l(px(width))
            .border_r(px(width))
            .rounded_b(round),
    };
    if look == Look::Bound && cap.part != Part::EnterTop {
        key = key.child(
            div()
                .absolute()
                .left(px(1.))
                .right(px(1.))
                .bottom_0()
                .h(px(1.))
                .bg(lip),
        );
    }
    key
}

/// The rounding of ISO Enter's step, its outer corner on the top's bottom left: the caps' own, as far as the step
/// reaches before the foot.
fn step_radius(top: &Face, foot: &Face, unit: f32, corner: f32) -> f32 {
    let (top_left, _) = span(top.cap.x, top.cap.w, unit);
    let (foot_left, _) = span(foot.cap.x, foot.cap.w, unit);
    radius(corner).min(foot_left - top_left)
}

/// A box in the band: left, top, width, height.
type Area = (f32, f32, f32, f32);

/// Where ISO Enter's foot meets its top: a neck carrying the foot's sides up through the row gap from the step line,
/// and a patch of fill over the top's bottom edge between those sides. Each reaches a pixel above and below its ends
/// into the same ink, so a piece snapped a pixel off leaves no seam.
fn join_areas(foot: &Cap, unit: f32, width: f32) -> (Area, Area) {
    let (left, wide) = span(foot.x, foot.w, unit);
    let step = row_top(foot.row - 1, unit) + unit - CAP_GAP;
    let neck = (left, step - 1., wide, row_top(foot.row, unit) - step + 2.);
    let patch = (
        left + width,
        step - width - 1.,
        wide - 2. * width,
        width + 2.,
    );
    (neck, patch)
}

/// The join drawn in the foot's look, over both pieces.
fn join(foot: &Face, look: Look, unit: f32, ink: &Ink) -> [Div; 2] {
    let Inks {
        edge, fill, width, ..
    } = inks(look, ink);
    let placed = |(x, y, w, h): Area| div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
    let (neck, patch) = join_areas(&foot.cap, unit, width);
    let sides = placed(neck).border_color(edge).border_l(px(width));
    [sides.border_r(px(width)).bg(fill), placed(patch).bg(fill)]
}

impl SheetView {
    pub(in crate::g2::settings_pages::sheet_view) fn legend(
        &self,
        window: &Window,
        ink: &Ink,
    ) -> Option<Div> {
        self.sheet.keyboard.as_ref()?;
        let catalog = &self.sheet.catalog;
        let mut line = div()
            .h(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .text_color(ink.muted);
        if self.too_small(window) {
            return Some(
                line.whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(catalog.tr("keys.hint.keyboard"))),
            );
        }
        for (look, label) in [
            (Look::Bound, catalog.tr("keys.edit.bound")),
            (Look::Custom, catalog.tr("keys.edit.custom")),
            (Look::Lit, catalog.tr("keys.edit.active")),
        ] {
            let paint = inks(look, ink);
            line = line.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .size(px(10.))
                            .rounded(px(2.))
                            .border_1()
                            .border_color(paint.edge)
                            .bg(paint.fill),
                    )
                    .child(SharedString::from(label)),
            );
        }
        Some(line)
    }

    /// The drawn keyboard, when this window has room for it.
    pub(in crate::g2::settings_pages::sheet_view) fn keyboard_band(
        &self,
        window: &Window,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Painted<Unmirrored>> {
        let unit = self.unit(window)?;
        let scale = fit::text_scale(&self.typeface);
        let keyboard = self.sheet.keyboard.as_ref()?;
        let looks = self.keyboard_looks(keyboard);
        let faces = &keyboard.faces;
        let mut band = div()
            .relative()
            .w(px(keyboard_width(unit)))
            .h(px(keyboard_height(unit)))
            .debug_selector(|| "sheet-keyboard".into());
        // Contrast correction depends only on the four roles, never on the key position.
        let [bound, custom, faint, lit] =
            [Look::Bound, Look::Custom, Look::Faint, Look::Lit].map(|look| inks(look, ink));
        let foot = faces.iter().find(|face| face.cap.part == Part::EnterFoot);
        for (index, (face, look)) in faces.iter().zip(looks.iter().copied()).enumerate() {
            let paint = match look {
                Look::Bound => bound,
                Look::Custom => custom,
                Look::Faint => faint,
                Look::Lit => lit,
            };
            let mut drawn = cap(face, look, unit, scale, self.corner, paint);
            if let (Part::EnterTop, Some(foot)) = (face.cap.part, foot) {
                drawn = drawn.rounded_bl(px(step_radius(face, foot, unit, self.corner)));
            }
            let bit = face.holds;
            if self.editing() || !clickable(face) {
                band = band.child(drawn);
                continue;
            }
            let cap = if face.cap.part == Part::EnterFoot {
                faces
                    .iter()
                    .position(|f| f.cap.id == face.cap.id)
                    .unwrap_or(index)
            } else {
                index
            };
            band = band.child(
                drawn
                    .id(("sheet-key", index))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |view, over: &bool, _, cx| {
                        if bit == 0 {
                            if *over {
                                view.sheet.bindings.over = Some(cap);
                            } else if view.sheet.bindings.over == Some(cap) {
                                view.sheet.bindings.over = None;
                            }
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if bit == 0 {
                            view.stop_typing();
                            window.focus(&view.focus, cx);
                            view.sheet.inspect(cap);
                        } else {
                            view.sheet.toggle_layer(bit);
                        }
                        cx.notify();
                    })),
            );
        }
        // Drawn after every cap, so it lies over both of Enter's pieces whatever their order.
        if let Some((foot, look)) = faces
            .iter()
            .zip(looks.iter().copied())
            .find(|(face, _)| face.cap.part == Part::EnterFoot)
        {
            band = band.children(join(foot, look, unit, ink));
        }
        // A keyboard is a thing on the desk: a right-to-left window draws it as it lies, Esc on the left.
        Some(unmirrored(
            div()
                .flex_none()
                .p(px(TRAY_PAD))
                .rounded(px(self.corner))
                .bg(tray(ink))
                .debug_selector(|| "sheet-tray".into())
                .child(band),
        ))
    }
}

#[cfg(test)]
#[path = "caps_tests.rs"]
mod tests;
