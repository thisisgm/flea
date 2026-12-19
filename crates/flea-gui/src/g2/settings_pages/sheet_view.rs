//! Draws the keyboard sheet to the keymap boards: two columns of groups, or the query field over ranked results.
use super::geometry::{CLAMP, GAP};
use super::input::{Editor, Field, Host};
use super::marks;
use super::probe::Probe;
use super::seams::{Ink, Request};
use super::sheet::{Sheet, Sources};
use super::view::SettingsView;
use crate::g2::context_menus::keycaps;
use crate::list::Typeface;
use gpui::{
    div, prelude::*, px, Context, EventEmitter, FocusHandle, FontWeight, Render, SharedString,
    Window,
};

#[path = "sheet_geometry.rs"]
mod fit;
mod rows;
mod scroll;
pub use fit::card_rect;

#[cfg(test)]
#[path = "i18n_fit_tests.rs"]
mod i18n_fit_tests;
#[cfg(test)]
#[path = "sheet_size_tests.rs"]
mod sheet_size_tests;

// Board keymap: a 628 by 684 card padded 16, the key column 117 plus a 5px margin, columns 14 apart, 19px headings over 25px rows.
pub const SHEET_W: f32 = 628.;
pub const SHEET_H: f32 = 684.;
pub const PAD: f32 = 16.;
pub const KEY_COL: f32 = 117.;
pub const KEY_ROW: f32 = 25.;
pub const HEAD_SLOT: f32 = 19.;
pub const COL_GAP: f32 = 14.;
// The title's 16px line, the field and the hairline with the card's 12px gaps between them.
const TITLE_H: f32 = 20.;
const FIELD_H: f32 = 30.;
const STACK_GAP: f32 = 12.;

pub struct SheetView {
    pub(super) editor: Editor,
    pub sheet: Sheet,
    pub focus: FocusHandle,
    pub(super) results_focus: FocusHandle,
    pub typeface: Typeface,
    /// The compositor's rounding, a seam for the theme service as Facts.corner is for Settings.
    pub corner: f32,
    /// The scrolled body and its content as the latest frame laid them out.
    pub probe: Probe,
    key_col: f32,
    // A keyboard group switch while the sheet is open relabels its keys at once.
    _layout: gpui::Subscription,
}

impl EventEmitter<Request> for SheetView {}

impl SheetView {
    pub fn new(mut sheet: Sheet, cx: &mut Context<Self>) -> Self {
        sheet.set_keycaps(keycaps::watch(cx));
        Self {
            _layout: keycaps::follow(cx, |view: &mut Self, caps| view.sheet.set_keycaps(caps)),
            sheet,
            editor: Editor::default(),
            focus: cx.focus_handle(),
            results_focus: cx.focus_handle(),
            typeface: Typeface::omarchy_default(),
            corner: super::seams::COMPOSITOR_CORNER_DEFAULT,
            probe: Probe::default(),
            key_col: KEY_COL,
        }
    }

    pub(crate) fn set_sources(&mut self, sources: Sources, cx: &mut Context<Self>) {
        self.sheet.set_sources(sources);
        cx.notify();
    }
}

impl Render for SheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.sheet.ranked.is_empty() && self.results_focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        self.sync_editor();
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let ink = Ink::inherited(&window.text_style(), theme);
        let searching = !self.sheet.query.is_empty() || !self.editor.entry.text.is_empty();
        self.key_col = fit::key_column(&self.sheet, &self.typeface, window);
        let measured = self.laid_out(window, cx);
        let (left, top, card_w, card_h) =
            fit::for_sheet(&self.sheet, &self.typeface, self.key_col, window);
        // Keep the query anchored while fitting the result column and card to the matches.
        let card_h = if searching {
            self.key_col = (0..self.sheet.ranked.len())
                .map(|index| fit::drawn_keys(self.sheet.result_keys(index), &self.typeface, window))
                .fold(0_f32, f32::max);
            let head = 2. + 2. * PAD + TITLE_H + 1. + FIELD_H + 3. * STACK_GAP;
            card_h.min(head + KEY_ROW * self.sheet.ranked.len().max(1) as f32)
        } else {
            card_h
        };
        let title = self.sheet.catalog.tr("keys.action.keymapSheet");
        let mut card = div()
            .id("sheet-card")
            .debug_selector(|| "sheet-card".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(card_w))
            .h(px(card_h))
            .p(px(PAD))
            .flex()
            .flex_col()
            .gap(px(STACK_GAP))
            .overflow_hidden()
            .bg(ink.surface)
            .border_1()
            .border_color(ink.muted_frame)
            .rounded(px(self.corner))
            .child(
                div()
                    .h(px(TITLE_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(title)),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .font_weight(FontWeight::NORMAL)
                            .text_size(self.typeface.caption)
                            .text_color(ink.muted)
                            .child("esc"),
                    ),
            )
            .child(div().h(px(1.)).flex_none().bg(ink.rule));
        card = if searching {
            card.child(
                SettingsView::field(
                    cx.entity(),
                    &ink,
                    self.corner,
                    &self.typeface,
                    super::geometry::Scale::default(),
                    self.focus.is_focused(window),
                    super::input_host::clear_button(
                        div()
                            .id("sheet-query-clear")
                            .debug_selector(|| "sheet-query-clear".into()),
                        self,
                        cx,
                        |view, cx| {
                            view.editor.clear();
                            view.sheet.query_changed(String::new());
                            cx.notify();
                        },
                    ),
                )
                .flex_none(),
            )
            .child(self.results(&ink, window, cx))
        } else {
            card.child(self.columns(&measured, &ink, cx)).child(
                div()
                    .absolute()
                    .left(px(PAD + 32.))
                    .right(px(PAD + 30.))
                    .top(px(PAD + TITLE_H + 1. + 2. * STACK_GAP))
                    .h(px(FIELD_H))
                    .child(Field::mount(cx.entity(), &self.typeface, false)),
            )
        };
        let card = marks::card(card);
        marks::ground(
            div()
                .on_children_prepainted(self.probe.first_child("card"))
                .id("sheet-ground"),
            cx.listener(|view, _, _, cx| {
                view.sheet.requests.push(Request::Close);
                view.flush(cx);
            }),
        )
        .track_focus(&self.focus)
        .on_key_down(cx.listener(Self::key_down))
        .size_full()
        .relative()
        .bg(ink.scrim)
        .font_family(self.typeface.font.family.clone())
        .text_size(self.typeface.caption)
        .text_color(ink.foreground)
        .child(card)
    }
}
