//! FilterStrip shares Search's header metrics, with a funnel, query, summary and exit hint.
use super::{
    buttons::ButtonSizes,
    present::{StripKind, StripText},
};
#[path = "../../strips/filter_query.rs"]
mod query_paint;
#[path = "shaped.rs"]
mod shaped;
#[path = "strip_input.rs"]
mod strip_input;
use crate::list::{Palette, Typeface};
use gpui::{
    fill, point, px, relative, size, App, Bounds, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, SharedString, Style, TextAlign, TextRun,
    TransformationMatrix, TruncateFrom, Window,
};
use query_paint::QueryLine;
use shaped::Shaped;
use std::{cell::RefCell, rc::Rc};
pub(crate) use strip_input::StripInput;

// The filter and Search share the header's band.
pub use crate::g2::file_search::strip::HEIGHT;
use crate::g2::file_search::strip::{
    CARET_GAP, CARET_H, CARET_W, HAIRLINE as RULE, RULE_OPACITY as RULE_ALPHA,
};
pub(super) use crate::g2::file_search::strip::{GAP, MARK, PAD_X};
const ELLIPSIS: &str = "\u{2026}";
const FUNNEL: (&str, &[u8]) = (
    "flea-mark:filter",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M3 4h18l-7 8v7l-4 2v-9z"/></svg>"#,
);
const JUMP_MARK: (&str, &[u8]) = (
    "flea-mark:jump",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M4 12h11 M10 7l5 5-5 5 M20 5v14"/></svg>"#,
);

/// Where the last frame put each part, read by tests and the visual probe instead of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Laid {
    pub mark: Bounds<Pixels>,
    pub query: Bounds<Pixels>,
    pub caret: Option<Bounds<Pixels>>,
    pub summary: Option<Bounds<Pixels>>,
    pub way_out: Bounds<Pixels>,
    pub rule: Bounds<Pixels>,
}

/// The strip's state across frames: its words, the face, the shaped lines and where they went.
pub struct StripState {
    pub text: StripText,
    pub typeface: Typeface,
    pub(crate) query: QueryLine,
    pub(crate) input: Option<StripInput>,
    pub(crate) external_query: bool,
    summary: Shaped,
    way_out: Shaped,
    // The summary cut to its room: the full words, room and face it was cut for, the cut words.
    cut_for: Option<(SharedString, Pixels, Pixels, gpui::Font)>,
    cut: Option<SharedString>,
    elided: Shaped,
    pub laid: Option<Laid>,
    pub shaped: usize,
    pub recuts: usize,
}

impl StripState {
    /// The list header's height; a strip with buttons is never shorter than the pointer floor they keep.
    pub(crate) fn height(&self) -> f32 {
        let header = crate::list::Metrics::for_typeface(&self.typeface).header;
        if self.text.pin.is_some() || self.text.jump_clear.is_some() {
            header.max(crate::controls::HIT_MIN)
        } else {
            header
        }
    }

    /// The summary words the last frame painted, cut and closed by an ellipsis when they overran their room.
    pub fn summary_drawn(&self) -> Option<&SharedString> {
        self.laid.and_then(|laid| laid.summary)?;
        let line = if self.cut.is_some() {
            &self.elided
        } else {
            &self.summary
        };
        line.key.as_ref().map(|key| &key.0)
    }

    pub fn new(typeface: Typeface) -> Self {
        Self {
            text: StripText::default(),
            typeface,
            query: QueryLine::default(),
            input: None,
            external_query: false,
            summary: Shaped::default(),
            way_out: Shaped::default(),
            cut_for: None,
            cut: None,
            elided: Shaped::default(),
            laid: None,
            shaped: 0,
            recuts: 0,
        }
    }
}

pub struct StripElement {
    pane_height: Option<f32>,
    state: Rc<RefCell<StripState>>,
}

impl StripElement {
    pub fn new(state: Rc<RefCell<StripState>>) -> Self {
        Self {
            state,
            pane_height: None,
        }
    }

    pub(crate) fn for_pane(state: Rc<RefCell<StripState>>) -> Self {
        let height = state.borrow().height();
        Self {
            state,
            pane_height: Some(height),
        }
    }
}

impl Element for StripElement {
    type RequestLayoutState = ();
    type PrepaintState = (Palette, bool);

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
            size: size(
                relative(1.).into(),
                px(self.pane_height.unwrap_or(HEIGHT)).into(),
            ),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Palette, bool) {
        let mut palette = Palette::inherited(
            &window.text_style(),
            cx.try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default(),
        );
        palette.metadata = crate::palette::small_label(palette.background, palette.metadata);
        let mut state = self.state.borrow_mut();
        let StripState {
            text,
            typeface,
            query,
            summary,
            way_out,
            cut_for,
            cut,
            elided,
            laid,
            shaped,
            recuts,
            input,
            external_query,
        } = &mut *state;
        let before = [&summary.key, &way_out.key, &elided.key].map(Clone::clone);
        let query_before = query.shapings;
        let font = typeface.font.clone();
        let (left, top) = (bounds.origin.x, bounds.origin.y);
        let height = self.pane_height.unwrap_or(HEIGHT);
        let scale = height / HEIGHT;
        let pad = px(PAD_X * scale);
        let gap = px(GAP * scale);
        let line_height = px(height - RULE);
        let middle = |height: Pixels| top + (line_height - height) / 2.;
        let side = px(MARK * scale);
        let mark = Bounds::new(point(left + pad, middle(side)), size(side, side));
        let query_x = mark.right() + gap;
        let pinned = text.pin.as_ref().is_some_and(|pin| pin.pinned);
        let way_ink = if pinned {
            crate::palette::small_label(palette.background, palette.controls.focus)
        } else {
            palette.metadata
        };
        let way_w = way_out
            .get(&text.way_out, way_ink, typeface.caption, &font, window)
            .width();
        // The pin and the clear button take the trailing edge, each a step after what it follows.
        let buttons = if text.pin.is_some() {
            px(ButtonSizes::at(scale).step * 2.)
        } else if text.jump_clear.is_some() {
            px(ButtonSizes::at(scale).step)
        } else {
            px(0.)
        };
        let right = left + bounds.size.width - pad - buttons;
        let way_box = Bounds::new(point(right - way_w, top), size(way_w, line_height));
        let query_room = (way_box.left() - gap - query_x).max(px(0.));
        let clip = Bounds::new(point(query_x, top), size(query_room, line_height));
        // The typed line scrolls under its caret; any other is cut to the room before the way out.
        let words = if input.is_some() || *external_query {
            text.query.clone()
        } else {
            query.stand(clip);
            query.fit(&text.query, query_room, typeface.body, &font, window)
        };
        let query_w = query.get(&words, palette.foreground, typeface.body, &font, window);
        let query_box = Bounds::new(point(query_x, top), size(query_w, line_height));
        let caret_size = size(px(CARET_W * scale), px(CARET_H * scale));
        let caret_gap = px(CARET_GAP * scale);
        let caret_y = middle(caret_size.height);
        let mut caret = text
            .caret
            .then(|| Bounds::new(point(query_box.right() + caret_gap, caret_y), caret_size));
        // Reserve the caret slot even when committed so the counter stays horizontally steady on Enter.
        let end = query_box.right() + caret_gap + caret_size.width;
        let x = end + gap;
        let room = way_box.left() - gap - x;
        let focused = input.as_ref().map_or(text.caret, |i| {
            window.is_window_active() && i.focused(window, cx)
        });
        let summary_ink = text.summary_tone.ink(&palette, focused);
        // A cut query leaves only a sliver, which the summary does not take.
        let whole = words == text.query;
        let summary_box = (whole && !text.summary.is_empty() && room > px(0.)).then(|| {
            let full = summary.get(&text.summary, summary_ink, typeface.caption, &font, window);
            let mut width = full.width();
            if width <= room {
                (*cut, *cut_for) = (None, None);
            } else {
                // FilterStrip.qml elides right: the words that fit before "esc clears", then an ellipsis, recut only when either changes.
                let key = (text.summary.clone(), room, typeface.caption, font.clone());
                if cut_for.as_ref() != Some(&key) {
                    let run = TextRun {
                        len: text.summary.len(),
                        font: font.clone(),
                        color: summary_ink,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let (label, _) = window
                        .text_system()
                        .line_wrapper(font.clone(), typeface.caption)
                        .truncate_line(
                            text.summary.clone(),
                            room,
                            ELLIPSIS,
                            &[run],
                            TruncateFrom::End,
                        );
                    *cut = Some(label);
                    *cut_for = Some(key);
                    *recuts += 1;
                }
                let words = cut.clone().unwrap_or_default();
                width = elided
                    .get(&words, summary_ink, typeface.caption, &font, window)
                    .width()
                    .min(room);
            }
            Bounds::new(point(x, top), size(width, line_height))
        });
        let rule = Bounds::new(
            point(left, top + px(height - RULE)),
            size(bounds.size.width, px(RULE)),
        );
        *shaped += [&summary.key, &way_out.key, &elided.key]
            .iter()
            .zip(&before)
            .filter(|(now, was)| ***now != **was)
            .count()
            + query.shapings
            - query_before;
        if let Some(input) = input {
            let entry = input.entry(cx);
            let band = Bounds::new(point(query_x, caret_y), size(query_room, caret_size.height));
            caret = query.place(clip, band, caret_size.width, caret_gap, &entry.borrow());
        }
        *laid = Some(Laid {
            mark,
            query: query_box,
            caret,
            summary: summary_box,
            way_out: way_box,
            rule,
        });
        (palette, focused)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (palette, focused): &mut (Palette, bool),
        window: &mut Window,
        cx: &mut App,
    ) {
        let state = self.state.borrow();
        let Some(laid) = state.laid else { return };
        crate::controls::paint_field(
            bounds,
            palette.controls,
            crate::compositor::corner(cx),
            *focused,
            false,
            window,
        );
        if !*focused {
            window.paint_quad(fill(laid.rule, palette.foreground.opacity(RULE_ALPHA)));
        }
        let glyph = match state.text.kind {
            StripKind::Filter => FUNNEL,
            StripKind::Jump => JUMP_MARK,
        };
        let _ = window.paint_svg(
            laid.mark,
            SharedString::new_static(glyph.0),
            Some(glyph.1),
            TransformationMatrix::unit(),
            palette.controls.focus,
            cx,
        );
        let line_height = laid.query.size.height;
        if !state.external_query {
            window.with_unmirrored(state.query.unit(laid, state.input.is_some()), |window| {
                state
                    .query
                    .paint(laid, palette, state.input.as_ref(), window, cx);
            });
        }
        let summary_line = if state.cut.is_some() {
            &state.elided.line
        } else {
            &state.summary.line
        };
        if let (Some(line), Some(summary)) = (summary_line, laid.summary) {
            let _ = line.paint(
                summary.origin,
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if let Some(line) = &state.way_out.line {
            let _ = line.paint(
                laid.way_out.origin,
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

#[cfg(test)]
#[path = "strip_bidi_tests.rs"]
mod bidi_tests;
