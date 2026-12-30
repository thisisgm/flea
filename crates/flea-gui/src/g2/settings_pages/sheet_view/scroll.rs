//! The sheet's scroll: the resting grid or the results under the wheel, and the highlighted result kept in view.
use super::{card_rect, results::ResultRows, SheetView, FIELD_H, PAD, STACK_GAP, TITLE_H};
use crate::g2::settings_pages::sheet::PaletteScroll;
use crate::g2::settings_pages::wheel::travel;
use gpui::{div, prelude::*, px, Context, Div, KeyDownEvent, ScrollEvent, Window};

/// What the last frame laid out, read before the probe clears for this one.
pub(super) struct Measured {
    pub most: f32,
    pub body: f32,
    pub feet: [Option<Foot>; 2],
}

/// A resting column's end and its last row's middle, measured from the content's top.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Foot {
    pub end: f32,
    pub half: f32,
}

pub(super) const LAST_ROWS: [&str; 2] = ["last-0", "last-1"];
pub(super) const COLUMNS: [&str; 2] = ["column-0", "column-1"];

impl SheetView {
    /// The results' height inside a card fitted to this window.
    fn viewport(&self, window: &Window) -> f32 {
        let viewport = self.room(window);
        let (_, _, _, height) = card_rect(f32::from(viewport.width), f32::from(viewport.height));
        height - 2. - 2. * PAD - TITLE_H - 1. - FIELD_H - 3. * STACK_GAP
    }

    /// The clipped body under the card's head, its content drawn at the sheet's scroll.
    pub(super) fn body(&self, content: Div, cx: &mut Context<Self>) -> Div {
        self.body_to(None, content, cx)
    }

    /// The same body with its content shown only down to a cut, clear ground below it.
    pub(super) fn body_to(&self, cut: Option<f32>, content: Div, cx: &mut Context<Self>) -> Div {
        let content = content
            .absolute()
            .left_0()
            .right_0()
            .top(px(-self.sheet.scroll));
        self.probe
            .attach(div(), "body")
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .on_scroll(cx.listener(Self::wheel))
            .child(
                div()
                    .debug_selector(|| "sheet-shown".into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .map(|shown| match cut {
                        Some(cut) => shown.h(px(cut)).overflow_hidden(),
                        None => shown.bottom_0(),
                    })
                    .child(self.probe.attach(content, "content")),
            )
    }

    /// How far the body can scroll, from the latest frame's boxes.
    pub(super) fn most(&self) -> f32 {
        match (self.probe.bounds("body"), self.probe.bounds("content")) {
            (Some(body), Some(content)) => {
                f32::from(content.size.height - body.size.height).max(0.)
            }
            _ => 0.,
        }
    }

    /// Each resting column's foot as the latest frame laid it out.
    fn feet(&self) -> [Option<Foot>; 2] {
        let content = self.probe.bounds("content");
        [0, 1].map(|side| {
            let (content, column, last) = (
                content?,
                self.probe.bounds(COLUMNS[side])?,
                self.probe.bounds(LAST_ROWS[side])?,
            );
            Some(Foot {
                end: f32::from(column.bottom() - content.top()),
                half: f32::from(last.center().y - content.top()),
            })
        })
    }

    pub(super) fn laid_out_palette(&mut self, layout: &super::palette_layout::Layout) {
        if std::mem::take(&mut self.sheet.moved)
            && let Some((top, bottom)) = layout.selected
        {
            self.sheet.palette_scroll = PaletteScroll::Selection;
            let scroll = self.sheet.scroll;
            self.sheet.scroll = if top < scroll {
                top
            } else if bottom > scroll + layout.body {
                bottom - layout.body
            } else {
                scroll
            };
        }
        self.sheet.scroll = self.sheet.scroll.min(layout.scroll_limit);
        self.probe.clear();
    }

    pub(super) fn reveal_wheel_hidden_selection(&mut self, window: &Window) -> bool {
        if self.sheet.palette_scroll != PaletteScroll::Wheel || !self.sheet.browsed {
            return false;
        }
        let layout = self.palette_layout(window);
        let Some((_, bottom)) = layout.selected else {
            return false;
        };
        // Row labels use the caption font and sit centered in the result slot.
        let center = bottom - layout.row / 2.;
        let half = f32::from(self.typeface.caption) / 2.;
        let scroll = self.sheet.scroll.min(layout.scroll_limit);
        let hidden = center - half < scroll || center + half > scroll + layout.body;
        self.sheet.moved |= hidden;
        hidden
    }

    /// Before a frame it reveals a moved key's row, clamps the scroll and returns what the last frame measured.
    pub(super) fn laid_out(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        rows: &ResultRows,
    ) -> Measured {
        let body = self.probe.bounds("body");
        let viewport = body.map_or_else(|| self.viewport(window), |b| f32::from(b.size.height));
        let (most, feet) = (self.most(), self.feet());
        if std::mem::take(&mut self.sheet.moved) && self.searching() {
            self.sheet.reveal(viewport, rows.height);
        }
        self.sheet.scroll = self.sheet.scroll.min(most);
        self.probe.clear();
        let row_height_changed = self
            .result_row_height
            .replace(rows.height)
            .is_some_and(|height| height != rows.height);
        let stacked = rows.stacked();
        cx.on_next_frame(window, move |view, _, cx| {
            let live = view.sheet.keyboard.is_some();
            let resized = live && view.probe.bounds("body").map(|b| b.size) != body.map(|b| b.size);
            // Reveal against the newly measured body once, after either row layout transition.
            let layout_changed = row_height_changed || (stacked && resized);
            let reveal = layout_changed && live && view.sheet.chosen();
            if reveal {
                view.sheet.moved = true;
            }
            if reveal || resized || (view.most() - most).abs() > 0.5 || view.feet() != feet {
                cx.notify();
            }
        });
        Measured {
            most,
            body: viewport,
            feet,
        }
    }

    pub(in crate::g2::settings_pages) fn page_shortcuts(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "pagedown" | "pageup") || event.keystroke.modifiers.modified() {
            return false;
        }
        let rows = self.result_rows(self.card(window).2);
        if !rows.stacked() {
            return false;
        }
        let viewport = self
            .probe
            .bounds("body")
            .map_or(0., |b| f32::from(b.size.height));
        let page = ((viewport / rows.height).floor() as i64).max(1);
        self.sheet
            .page_results(if key == "pagedown" { page } else { -page });
        window.focus(&self.results_focus, cx);
        cx.notify();
        true
    }

    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let palette = self.sheet.is_palette();
        let most = if palette {
            self.palette_layout(window).scroll_limit
        } else {
            self.most()
        };
        self.sheet.hover = None;
        let viewport = self
            .probe
            .bounds("body")
            .map_or(0., |bounds| bounds.size.height.into());
        let travel = travel(event.delta, viewport);
        let scroll = (self.sheet.scroll + travel).clamp(0., most);
        if palette && travel != 0. && scroll != self.sheet.scroll {
            self.sheet.palette_scroll = PaletteScroll::Wheel;
            self.sheet.moved = false;
        }
        self.sheet.scroll = scroll;
        cx.notify();
    }
}

#[cfg(test)]
#[path = "scroll_enter_tests.rs"]
mod tests;
