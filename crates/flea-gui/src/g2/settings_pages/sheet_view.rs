//! Draws the keyboard sheet to the keymap boards: two columns of groups, or the query field over ranked results.
use super::geometry::{CLAMP, GAP};
use super::input::{Editor, Field, Host};
use super::marks::{self, washed};
use super::probe::Probe;
use super::seams::{Ink, Request};
use super::sheet::{Hover, Sheet, Sources};
use super::view::SettingsView;
use crate::g2::context_menus::keycaps;
use crate::list::Typeface;
use flea::ui_logic_settings_pages::sheet::match_of;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Context, Div,
    EventEmitter, FocusHandle, Render, SharedString, Stateful, Window,
};

mod banner;
mod controls;
mod keyboard;
mod palette;
mod palette_input;
mod palette_layout;
mod plan;
mod record;
mod results;
use record::Edit;
#[path = "sheet_geometry.rs"]
mod fit;
mod scroll;
pub use fit::card_rect;
use scroll::{Measured, COLUMNS, LAST_ROWS};

#[cfg(test)]
#[path = "i18n_fit_tests.rs"]
mod i18n_fit_tests;
#[cfg(test)]
#[path = "palette_layout_tests.rs"]
mod palette_layout_tests;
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
pub const EDIT_ROW: f32 = 28.;
const ROW_PAD: f32 = 8.;

pub fn result_heading(index: usize) -> f32 {
    // The card already supplies the first 12px above the list.
    14. + 16. + 6. - if index == 0 { STACK_GAP } else { 0. }
}

const COLUMN_FADE: f32 = 18.;
// The title's 16px line, the field and the hairline with the card's 12px gaps between them.
const TITLE_H: f32 = 20.;
const FIELD_H: f32 = 30.;
const STACK_GAP: f32 = 12.;

pub struct SheetView {
    pub(super) editor: Editor,
    pub sheet: Sheet,
    edit: Edit,
    pub focus: FocusHandle,
    pub(super) results_focus: FocusHandle,
    pub typeface: Typeface,
    /// The compositor's rounding, a seam for the theme service as Facts.corner is for Settings.
    pub corner: f32,
    /// The scrolled body and its content as the latest frame laid them out.
    pub probe: Probe,
    result_row_height: Option<f32>,
    /// The title bar the window draws itself, as the latest frame had it.
    band: gpui::Pixels,
    #[cfg(test)]
    palette_label_layout: std::cell::RefCell<Option<gpui::TextLayout>>,
    key_col: f32,
    edit_width: f32,
    reset_width: f32,
    // A keyboard group switch while the sheet is open relabels its keys at once.
    _layout: gpui::Subscription,
    // Losing the window forgets held keys, whose key-up lands elsewhere.
    pub(super) blur: Option<gpui::Subscription>,
}

impl EventEmitter<Request> for SheetView {}

impl SheetView {
    pub fn new(mut sheet: Sheet, cx: &mut Context<Self>) -> Self {
        sheet.set_keycaps(keycaps::watch(cx));
        Self {
            _layout: keycaps::follow(cx, |view: &mut Self, caps| view.sheet.set_keycaps(caps)),
            blur: None,
            sheet,
            edit: Edit::Idle,
            editor: Editor::default(),
            focus: cx.focus_handle(),
            results_focus: cx.focus_handle(),
            typeface: Typeface::omarchy_default(),
            corner: super::seams::COMPOSITOR_CORNER_DEFAULT,
            probe: Probe::default(),
            result_row_height: None,
            band: px(0.),
            #[cfg(test)]
            palette_label_layout: Default::default(),
            key_col: KEY_COL,
            edit_width: 56.,
            reset_width: 56.,
        }
    }

    pub(crate) fn set_sources(&mut self, sources: Sources, cx: &mut Context<Self>) {
        self.sheet.set_sources(sources);
        cx.notify();
    }

    /// The key column: alternatives split by a muted slash, the typed run washed when only the keys match.
    fn keys(
        &self,
        action: &str,
        keys: &str,
        run: Option<(usize, usize)>,
        lifted: bool,
        ink: &Ink,
    ) -> Div {
        let mut column = div()
            .debug_selector(|| format!("sheet-keys-{keys}"))
            .on_children_prepainted(self.probe.children(format!("keys:{keys}")))
            .w(px(self.key_col))
            .flex_none()
            .overflow_hidden()
            .when(self.sheet.keyboard.is_none(), |col| {
                col.mr(px(fit::KEY_MARGIN))
            })
            .flex()
            .justify_end()
            .whitespace_nowrap()
            .text_color(ink.foreground);
        if run.is_some() && self.sheet.keyboard.is_none() {
            return column.child(washed(keys, run, lifted, ink.wash14, 0.));
        }
        let mut offset = 0;
        for (index, key) in keys.split(" / ").enumerate() {
            if index > 0 {
                column = column.child(div().text_color(ink.muted).child(" / "));
            }
            let end = offset + key.chars().count();
            let local = run.and_then(|(start, len)| {
                let left = start.max(offset);
                let right = (start + len).min(end);
                (left < right).then(|| (left - offset, right - left))
            });
            let mut part = *ink;
            if self.sheet.custom_chord(action, key) {
                part.foreground = results::custom_ink(ink, local.is_some());
            }
            column = column.child(if local.is_some() {
                washed(key, local, false, part.wash14, 0.).text_color(part.foreground)
            } else {
                self.key_part(key, &part)
            });
            offset = end + 3;
        }
        column
    }

    /// The groups split into two columns at the first group that would pass half the rows, each faded at its own foot.
    fn columns(&self, measured: &Measured, ink: &Ink, cx: &mut Context<Self>) -> Stateful<Div> {
        let groups = self.sheet.groups();
        let last = [0, 1].map(|side| groups.iter().rposition(|(on, ..)| *on == side));
        let mut columns: [Vec<AnyElement>; 2] = [Vec::new(), Vec::new()];
        for (index, (side, group, rows)) in groups.iter().enumerate() {
            let side = *side;
            columns[side].push(self.heading(group.label_key, ink).into_any_element());
            for (at, row) in rows.iter().enumerate() {
                let line = div()
                    .h(px(KEY_ROW))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .child(self.keys(row.action, self.sheet.cap(&row.keys), None, false, ink))
                    .child(
                        div()
                            .debug_selector(move || format!("sheet-label-{index}-{at}"))
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(row.label.clone())),
                    );
                let line = if last[side] == Some(index) && at + 1 == rows.len() {
                    self.probe.masked(line, LAST_ROWS[side])
                } else {
                    line
                };
                let line =
                    self.hovering(line, row.action, Hover::Action(row.action.into()), ink, cx);
                columns[side].push(line.into_any_element());
            }
        }
        let below = measured.most - self.sheet.scroll > 1.;
        let foot = self.sheet.scroll + measured.body;
        let mut grid = div().flex().items_start().gap(px(COL_GAP));
        for (side, rows) in columns.into_iter().enumerate() {
            let rows = self.probe.attach(
                div().flex_none().flex().flex_col().children(rows),
                COLUMNS[side],
            );
            let column = div()
                .flex_1()
                .min_w_0()
                .relative()
                .debug_selector(move || format!("sheet-column-{side}"));
            // Board keymap: a column running past the body's foot is cut there, one ending within a row of it on its last row's half.
            let cut = measured.feet[side]
                .filter(|_| below)
                .filter(|end| end.end > foot - 2. * (end.end - end.half))
                .map(|end| (end.end, if end.end > foot { foot } else { end.half }));
            // The rows are clipped at the cut rather than painted over, so a translucent ground never shows them under the fade.
            grid = grid.child(match cut {
                Some((end, cut)) => column
                    .h(px(end))
                    .child(
                        div()
                            .h(px(cut))
                            .overflow_hidden()
                            .debug_selector(move || format!("sheet-clip-{side}"))
                            .child(rows),
                    )
                    .child(Self::fade(side, cut, COLUMN_FADE, ink)),
                None => column.child(rows),
            });
        }
        self.body(grid, cx).id("sheet-rest")
    }

    /// The fade over a column's cut, as each clipped menu ends to say it scrolls.
    fn fade(side: usize, cut: f32, height: f32, ink: &Ink) -> Div {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(cut - height))
            .h(px(height))
            .debug_selector(move || format!("sheet-fade-{side}"))
            .bg(linear_gradient(
                180.,
                linear_color_stop(ink.surface.opacity(0.), 0.),
                linear_color_stop(ink.surface, 1.),
            ))
    }
}

impl Render for SheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if (!self.searching() || self.sheet.ranked.is_empty())
            && self.results_focus.is_focused(window)
        {
            window.focus(&self.focus, cx);
        }
        self.sync_editor();
        self.expire();
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let ink = self.sheet_ink(Ink::inherited(&window.text_style(), theme));
        self.band = crate::window::title_band::band(window, cx);
        let searching = self.searching();
        self.key_col = self.key_column(window);
        if self.sheet.editable() {
            let width = |key| {
                (fit::shaped(&self.sheet.catalog.tr(key), &self.typeface, window).ceil() + 14.)
                    .max(56.)
            };
            self.edit_width = width("plugins.add.confirm").max(width("keys.edit.change"));
            self.reset_width = width("keys.edit.reset");
        }
        let palette = self.sheet.is_palette().then(|| self.palette_layout(window));
        if let Some(layout) = &palette {
            self.laid_out_palette(layout);
        }
        let (left, top, card_w, card_h) = palette
            .as_ref()
            .map_or_else(|| self.card(window), |layout| layout.card);
        let title_h = palette.as_ref().map_or(TITLE_H, |layout| layout.title);
        let title = self.sheet_title();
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
            .when(palette.is_some(), |card| {
                card.px(px(palette_layout::INSET))
                    .pt(px(palette_layout::TOP_PAD))
                    .pb(px(palette_layout::BOTTOM_PAD))
                    .gap(px(palette_layout::STACK))
            })
            .overflow_hidden()
            .bg(ink.surface)
            .border_1()
            .border_color(ink.muted_frame)
            .rounded(px(self.corner))
            .child(self.title_bar(title, title_h, palette.is_some(), window, &ink, cx))
            .child(div().h(px(1.)).flex_none().bg(ink.rule))
            .children(self.keyboard_band(window, &ink, cx))
            .children(self.legend(window, &ink))
            .children(self.controls(window, &ink, cx));
        card = if let Some(layout) = palette {
            let scroll = self.sheet.scroll;
            let pad = palette_layout::BOTTOM_PAD;
            card.child(self.palette_search_field(window, &ink, layout.field, cx))
                .child(self.palette_results(&layout, &ink, window, cx))
                .child(crate::accessibility::announcement(
                    "palette-active-result",
                    self.palette_active_announcement(),
                    false,
                ))
                .children(
                    [
                        ("palette-scroll-top", pad + layout.body + 3., scroll > 0.),
                        ("palette-scroll-cue", pad - 4., scroll < layout.scroll_limit),
                    ]
                    .into_iter()
                    .filter(|&(_, _, visible)| visible && layout.body > 0.)
                    .map(|(cue, bottom, _)| {
                        div()
                            .debug_selector(move || cue.into())
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(bottom))
                            .h(px(1.))
                            .bg(ink.rule)
                    }),
                )
        } else {
            let rows = self.result_rows(card_w);
            let measured = self.laid_out(window, cx, &rows);
            if let Some(held) = self.held_rows(window, &measured, &ink, cx) {
                card.child(held)
            } else if self.sheet.keyboard.is_some() {
                card.child(self.results(&measured, &rows, &ink, window, cx))
            } else if searching {
                card.child(self.search_field(window, &ink, cx))
                    .child(self.results(&measured, &rows, &ink, window, cx))
            } else {
                let input = Field::mount(cx.entity(), self, &self.typeface, false, window, None);
                card.child(self.columns(&measured, &ink, cx)).child(
                    div()
                        .absolute()
                        .left(px(PAD + 32.))
                        .right(px(PAD + 30.))
                        .top(px(self.field_top(window)))
                        .h(px(FIELD_H))
                        .child(input),
                )
            }
        };
        let card = marks::card(card);
        marks::ground(
            div()
                .on_children_prepainted(self.probe.first_child("card"))
                .id("sheet-ground")
                .role(gpui::Role::Dialog)
                .aria_label(self.sheet_title()),
            cx.listener(|view, _, _, cx| {
                view.sheet.requests.push(Request::Close);
                view.flush(cx);
            }),
        )
        .track_focus(&self.focus)
        .on_key_down(cx.listener(Self::key_down))
        .map(|ground| Self::listen(ground, cx))
        .size_full()
        .relative()
        .bg(ink.scrim)
        .font_family(self.typeface.font.family.clone())
        .text_size(self.typeface.caption)
        .text_color(ink.foreground)
        .child(card)
    }
}
