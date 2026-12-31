//! The boards' Settings metrics, a mark painted as an alpha mask, and CSS letter-spacing for capitals.
use super::glyphs::{self, DROPBOX_ASPECT, TICK};
use crate::g2::settings_pages::geometry::Scale;
use gpui::{
    div, prelude::*, px, App, Bounds, Div, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, SharedString, Style, TransformationMatrix, Window,
};
use std::sync::Arc;

/// The boards' Settings row metrics, from boards/plugins-installed.html and its siblings.
pub mod metrics {
    pub const PAD_X: f32 = 14.;
    pub const GAP: f32 = 9.;
    pub const SLOT: f32 = 19.;
    pub const MARK: f32 = 16.;
    pub const ROW_GLYPH: f32 = 18.;
    pub const CHEVRON: f32 = 19.;
    pub const BOX: f32 = 18.;
    pub const TICK: f32 = 12.;
    pub const HEADING_TOP: f32 = 19.;
    pub const FIRST_HEADING_TOP: f32 = 16.;
    pub const HEADING_BOTTOM: f32 = 7.8;
    pub const HEADING_GAP: f32 = 7.;
    pub const TRACKING: f32 = 1.68;
    pub const PIN_HEIGHT: f32 = 26.;
    pub const ACTION_GLYPH: f32 = 12.;
    pub const ACTION_GAP: f32 = 8.;
    pub const CHIP: f32 = 24.;
    /// An option's side padding: the board's 7 px and the 1 px its removed border took.
    /// The inset and gap for segmented wells, choice triggers and swatches.
    pub const WELL_INSET: f32 = 3.;
    pub const WELL_GAP: f32 = 2.;
    /// A swatch strip: the line gap where a narrow pane wraps it, and the space under it.
    pub const CHIP_LINE_GAP: f32 = 6.;
    pub const GRID_BELOW: f32 = 12.;
    pub const ACCENT_TUCK: f32 = 4.;
    /// The Icons page's preview card: the space around it, its inner height pad and the caption's gap.
    pub const PREVIEW_ABOVE: f32 = 8.;
    pub const PREVIEW_PAD: f32 = 12.;
    pub const PREVIEW_CAPTION_GAP: f32 = 6.;
    pub const PREVIEW_BASELINE_INSET: f32 = 2.;
    /// A preview icon's side in logical pixels, independent of the text scale.
    pub const PREVIEW_ICON: f32 = 32.;
    /// A swatch inside its strip cell, borderless.
    pub const SWATCH: f32 = 14.;
    pub const SWATCH_PAD: f32 = 5.;
    /// A menu choice's trigger: the chevron and its gap after the value.
    pub const DROP_CHEVRON: f32 = 16.;
    pub const TRIGGER_GAP: f32 = 6.;
    pub const MIN_VALUE: f32 = 80.;
    pub const ROW_PAD_Y: f32 = 8.;
    pub const STACK_GAP: f32 = 2.;
    pub const WRAP_LINE: f32 = 17.5;
    pub const DESCRIPTION: [f32; 3] = [15., 14., 4.];
    /// A hint hangs under its own row: nothing above, the block gap below, and the label column on a gutter page.
    pub const HINT: [f32; 4] = [0., 14., 10., 42.];
    pub const HINT_TUCK: f32 = 2.;
    pub const RULE_ABOVE: f32 = 7.;
    pub const RULE_BELOW: f32 = 8.;
    pub const CARD_WIDTH: f32 = 498.;
    pub const CARD_PAD: f32 = 16.;
    pub const CARD_GAP: f32 = 12.;
    pub const CARD_TITLE: f32 = 16.;
    pub const BUTTONS_ABOVE: f32 = 10.;
    pub const FIELD: f32 = 30.;
    pub const FIELD_PAD: f32 = 9.;
    pub const FIELD_LABEL_GAP: f32 = 5.;
    pub const FIELD_TRACKING: f32 = 1.2;
    pub const CARET: f32 = 16.;
}

pub(super) fn swatch_metrics(scale: Scale) -> (f32, f32) {
    let sample = scale.of(metrics::SWATCH);
    let pad = scale.of(metrics::SWATCH_PAD).max(3.);
    let cell = (sample + 2. * pad).max(crate::controls::HIT_MIN);
    (sample, ((cell - sample) / 2.).ceil())
}

pub(super) fn checkbox_metrics(scale: Scale) -> (f32, f32) {
    let side = crate::controls::even_px(scale.of(metrics::BOX));
    let inset = ((side - scale.of(metrics::TICK)) / 2.).round().max(2.);
    (side, side - 2. * inset)
}

/// A mark painted as an alpha mask in one ink: a static glyph or a plugin's own mark.svg.
pub struct Mark {
    key: SharedString,
    data: MarkData,
    size: f32,
    aspect: f32,
    ink: Hsla,
}

enum MarkData {
    Static(&'static [u8]),
    Owned(Arc<[u8]>),
}

impl Mark {
    pub fn named(name: &str, size: f32, ink: Hsla) -> Option<Self> {
        let (key, data) = glyphs::glyph(name)?;
        let aspect = if name == "dropbox" {
            DROPBOX_ASPECT
        } else {
            1.
        };
        Some(Self {
            key,
            data: MarkData::Static(data),
            size,
            aspect,
            ink,
        })
    }

    pub(in crate::g2) fn trailing_chevron(name: &str, size: f32, ink: Hsla) -> Option<Div> {
        let (key, data) = crate::g2::settings_pages::glyphs::svg(name)?;
        let mark = Self {
            key,
            data: MarkData::Static(data),
            size,
            aspect: 1.,
            ink,
        };
        let bearing = chevron_bearing(name, size);
        // Keep the SVG's scale and the gap before it. Only its transparent trailing space enters the gutter.
        Some(div().flex_none().mr(px(-bearing)).child(mark))
    }

    #[cfg(test)]
    pub(super) fn key(&self) -> &str {
        &self.key
    }

    pub(super) fn tick(ink: Hsla, size: f32) -> Self {
        let (key, data) = crate::glyph_cut::styled(TICK.0, TICK.1);
        Self {
            key,
            data: MarkData::Static(data),
            size,
            aspect: 1.,
            ink,
        }
    }

    pub(super) fn owned(path: &str, data: Arc<[u8]>, size: f32, ink: Hsla) -> Self {
        Self {
            key: SharedString::from(format!("flea-st2-mark:{path}")),
            data: MarkData::Owned(data),
            size,
            aspect: 1.,
            ink,
        }
    }
}

impl Element for Mark {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: gpui::size(px(self.size).into(), px(self.size).into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let height = bounds.size.height * self.aspect;
        let shape = Bounds::new(
            gpui::point(
                bounds.origin.x,
                bounds.origin.y + (bounds.size.height - height) / 2.,
            ),
            gpui::size(bounds.size.width, height),
        );
        let data = match &self.data {
            MarkData::Static(data) => *data,
            MarkData::Owned(data) => data,
        };
        let _ = window.paint_svg(
            shape,
            self.key.clone(),
            Some(data),
            TransformationMatrix::unit(),
            self.ink,
            cx,
        );
    }
}

// CSS letter-spacing: each character with the spacing after it, the last one included.
pub(super) fn tracked(text: &str, language: &str, spacing: f32) -> Div {
    use crate::g2::status_feedback::caption::tracking_for;
    if tracking_for(language) == 0. {
        return div().flex_none().child(text.to_owned());
    }
    div()
        .flex()
        .flex_none()
        .pr(px(spacing))
        .gap(px(spacing))
        .children(text.chars().map(|c| SharedString::from(c.to_string())))
}

/// Letter-spaced text that wraps between words within `max_w`, preserving shaping for caseless scripts.
pub(super) fn wrapped_tracked(
    text: &str,
    language: &str,
    spacing: f32,
    space_w: f32,
    max_w: f32,
) -> Div {
    use crate::g2::status_feedback::caption::tracking_for;
    if tracking_for(language) == 0. {
        return div()
            .min_w_0()
            .w_full()
            .whitespace_normal()
            .child(SharedString::from(text.to_owned()));
    }
    let words = text.split(' ').filter(|word| !word.is_empty()).map(|word| {
        let chars = word.chars().count() as f32;
        let est = chars * (space_w.max(1.) * 1.4 + spacing);
        div()
            .flex()
            .when(est <= max_w, |w| w.flex_none())
            .when(est > max_w, |w| w.flex_wrap().min_w_0().max_w_full())
            .gap(px(spacing))
            .children(word.chars().map(|c| SharedString::from(c.to_string())))
    });
    div()
        .min_w_0()
        .w_full()
        .flex()
        .flex_wrap()
        .gap_x(px(space_w + 2. * spacing))
        .children(words)
}

pub(super) fn value(text: &str, ink: Hsla) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .text_color(ink)
        .child(SharedString::from(text.to_string()))
}

pub(super) fn heading(
    text: &str,
    probe: &crate::g2::settings_pages::probe::Probe,
    id: &str,
    scale: Scale,
    language: &str,
) -> Div {
    use crate::g2::status_feedback::caption::heading_for;
    probe.attach(
        tracked(
            &heading_for(text, language),
            language,
            scale.line(metrics::TRACKING),
        )
        .flex_shrink(1.)
        .min_w_0()
        .overflow_hidden()
        .relative()
        .font_weight(gpui::FontWeight::BOLD),
        format!("heading:{id}"),
    )
}

pub(super) fn heading_wrapped(
    text: &str,
    probe: &crate::g2::settings_pages::probe::Probe,
    id: &str,
    scale: Scale,
    language: &str,
    space_w: f32,
    max_w: f32,
) -> Div {
    use crate::g2::status_feedback::caption::heading_for;
    probe.attach(
        wrapped_tracked(
            &heading_for(text, language),
            language,
            scale.line(metrics::TRACKING),
            space_w,
            max_w,
        )
        .relative()
        .font_weight(gpui::FontWeight::BOLD),
        format!("heading:{id}"),
    )
}

pub(super) fn chevron_bearing(name: &str, size: f32) -> f32 {
    let bearing = match name {
        "chevron-left" => 8.,
        "chevron-down" => 4.,
        _ => 7.,
    };
    (size * bearing / 24.).round()
}
