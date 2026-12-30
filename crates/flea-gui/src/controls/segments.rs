use super::*;
use gpui::FontWeight;

#[derive(Clone, Copy)]
pub(crate) struct SegmentMetrics {
    pub thumb_h: f32,
    pub inset: f32,
    pub pad: f32,
    pub gap: f32,
}

impl SegmentMetrics {
    pub fn scaled(scale: f32) -> Self {
        Self {
            thumb_h: even_px(22. * scale),
            inset: (3. * scale).round(),
            pad: (9. * scale).round(),
            gap: (2. * scale).round(),
        }
    }

    pub fn option_width(self, label: f32) -> f32 {
        (label.ceil() + 2. * self.pad).max(self.hit_height())
    }

    pub fn hit_height(self) -> f32 {
        self.thumb_h.max(HIT_MIN)
    }
}

pub(crate) struct SegmentedTrack {
    pub colors: Colors,
    pub corner: f32,
    pub metrics: SegmentMetrics,
}

impl SegmentedTrack {
    pub fn width(metrics: SegmentMetrics, widths: impl Iterator<Item = f32>, count: usize) -> f32 {
        widths.map(|width| metrics.option_width(width)).sum::<f32>()
            + metrics.gap * count.saturating_sub(1) as f32
            + 2. * metrics.inset
    }

    pub fn height(metrics: SegmentMetrics) -> f32 {
        metrics.thumb_h + 2. * metrics.inset
    }

    pub fn well_offset(metrics: SegmentMetrics) -> f32 {
        ((metrics.hit_height() - Self::height(metrics)) / 2.).max(0.)
    }

    pub fn well(&self) -> Div {
        let inset = self.metrics.inset;
        let extra = (self.metrics.hit_height() - self.metrics.thumb_h) / 2.;
        let well_inset = Self::well_offset(self.metrics);
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .px(px(inset))
            .py(px((inset - extra).max(0.)))
            .gap(px(self.metrics.gap))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(well_inset))
                    .bottom(px(well_inset))
                    .rounded(px(control_radius(self.corner, Radius::Well(inset))))
                    .bg(self.colors.segments.well),
            )
    }

    pub fn option(
        &self,
        option: Stateful<Div>,
        content: impl IntoElement,
        selected: bool,
        enabled: bool,
        hover: bool,
    ) -> Stateful<Div> {
        const GROUP: &str = "segmented-option";
        let (fill, ink) = Self::option_paint(self.colors, selected, enabled, false, false);
        let thumb = div()
            .id("segmented-thumb")
            .flex()
            .w_full()
            .h(px(self.metrics.thumb_h))
            .items_center()
            .justify_center()
            .px(px(self.metrics.pad))
            .rounded(px(control_radius(self.corner, Radius::Standard)))
            .text_color(ink)
            .when_some(fill, |thumb, fill| thumb.bg(fill))
            .when(enabled, |thumb| {
                let (bg, ink) = Self::option_paint(self.colors, selected, enabled, false, true);
                thumb.when_some(bg, |thumb, bg| {
                    thumb.group_active(GROUP, move |style| style.bg(bg).text_color(ink))
                })
            })
            .when(!selected && enabled && hover, |thumb| {
                let (bg, ink) = Self::option_paint(self.colors, selected, enabled, true, false);
                thumb.when_some(bg, |thumb, bg| {
                    thumb.group_hover(GROUP, move |style| style.bg(bg).text_color(ink))
                })
            })
            .child(content);
        option
            .group(GROUP)
            .flex()
            .flex_none()
            .items_center()
            .h(px(self.metrics.hit_height()))
            .min_w(px(self.metrics.hit_height()))
            .child(thumb)
    }

    pub fn option_paint(
        colors: Colors,
        selected: bool,
        enabled: bool,
        hovered: bool,
        pressed: bool,
    ) -> (Option<Hsla>, Hsla) {
        let colors = colors.segments;
        match (enabled, selected, hovered, pressed) {
            (false, true, _, _) => (Some(colors.ghost), colors.ghost_ink),
            (false, false, _, _) => (None, colors.off_ink),
            (true, true, _, true) => (Some(colors.thumb_press), colors.thumb_ink),
            (true, true, _, false) => (Some(colors.thumb), colors.thumb_ink),
            (true, false, _, true) => (Some(colors.press), colors.hover_ink),
            (true, false, true, false) => (Some(colors.hover), colors.hover_ink),
            (true, false, false, false) => (None, colors.idle),
        }
    }

    pub fn label_width(label: &str, face: &crate::list::Typeface, window: &Window) -> f32 {
        let shaped = bidi_segment_label(label);
        let width = |weight| {
            let run = gpui::TextRun {
                len: shaped.len(),
                font: gpui::Font {
                    weight,
                    ..face.font.clone()
                },
                color: window.text_style().color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(
                        shaped.as_ref().to_owned().into(),
                        face.caption,
                        &[run],
                        None,
                    )
                    .width(),
            )
        };
        width(FontWeight::NORMAL).max(width(FontWeight::BOLD))
    }

    // Let the wider weight size the shared cell, even inside an auto-sized well.
    pub fn label(label: SharedString, selected: bool) -> Div {
        let shaped: SharedString = match bidi_segment_label(label.as_ref()) {
            std::borrow::Cow::Borrowed(_) => label,
            std::borrow::Cow::Owned(text) => text.into(),
        };
        let layer = |weight, visible: bool| {
            div()
                .col_start(1)
                .row_start(1)
                .whitespace_nowrap()
                .text_center()
                .font_weight(weight)
                .when(!visible, |text: Div| text.invisible())
                .child(shaped.clone())
        };
        div()
            .grid()
            .grid_cols_max_content(1)
            .grid_rows(1)
            .child(layer(FontWeight::NORMAL, !selected))
            .child(layer(FontWeight::BOLD, selected))
    }
}

/// Anchor a segment label that begins with digits and continues with RTL script so
/// leading numbers shape cleanly at the start of an RTL paragraph instead of being dropped.
pub(crate) fn bidi_segment_label(label: &str) -> std::borrow::Cow<'_, str> {
    use unicode_bidi::{bidi_class, BidiClass};
    let Some(first) = label.chars().next() else {
        return std::borrow::Cow::Borrowed(label);
    };
    if !matches!(bidi_class(first), BidiClass::EN | BidiClass::AN) {
        return std::borrow::Cow::Borrowed(label);
    }
    let rtl = label
        .chars()
        .find_map(|ch| match bidi_class(ch) {
            BidiClass::R | BidiClass::AL => Some(true),
            BidiClass::L => Some(false),
            _ => None,
        })
        .unwrap_or(false);
    if rtl {
        let mut out = String::with_capacity(label.len() + 3);
        out.push('\u{200f}');
        out.push_str(label);
        std::borrow::Cow::Owned(out)
    } else {
        std::borrow::Cow::Borrowed(label)
    }
}

pub(crate) const INLINE_MAX: usize = 5;

/// Keep the checkbox on the leading spine and put focus paint around it.
pub(crate) fn dialog_checkbox_row(
    row: Div,
    colors: Colors,
    corner: f32,
    scale: f32,
    focused: bool,
) -> Div {
    let scaled = |n: f32| px((n * scale).round());
    row.relative()
        .flex()
        .items_center()
        .gap(scaled(8.))
        .pr(scaled(8.))
        .py(scaled(5.))
        .when(focused, |row| {
            row.child(focus_bleed(colors, corner, scale, true))
        })
}

pub(crate) fn focus_track_insets(scale: f32) -> [f32; 4] {
    [5_f32, 8., 5., 10.].map(|value| (value * scale).round())
}

fn focus_bleed(colors: Colors, corner: f32, scale: f32, focused: bool) -> Div {
    let [top, right, bottom, left] = focus_track_insets(scale);
    focus_row(div(), colors, corner, focused)
        .absolute()
        .top(px(-top))
        .bottom(px(-bottom))
        .left(px(-left))
        .right(px(-right))
        .debug_selector(|| "control-focus-bleed".into())
}

pub(crate) fn focus_track(
    well: Div,
    colors: Colors,
    corner: f32,
    scale: f32,
    focused: bool,
) -> Div {
    div()
        .relative()
        .when(focused, |row| {
            row.child(focus_bleed(colors, corner, scale, true))
        })
        .child(well)
}

#[cfg(test)]
#[path = "segments_tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::{assert_option_fits, segment_hit_points};
