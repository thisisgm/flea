//! The sheet's resting columns and ranked results.
use super::scroll::{Measured, COLUMNS, LAST_ROWS};
use super::{Ink, SheetView, COL_GAP, GAP, HEAD_SLOT, KEY_ROW, PAD};
use crate::g2::settings_pages::marks::{spaced, washed};
use flea::ui_logic_settings_pages::{caps, sheet::match_of};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Context, Div,
    SharedString, Stateful, Window,
};

const COLUMN_FADE: f32 = 18.;

impl SheetView {
    /// The key column: alternatives split by a muted slash, the typed run washed when only the keys match.
    fn keys(&self, keys: &str, run: Option<(usize, usize)>, lifted: bool, ink: &Ink) -> Div {
        let mut column = div()
            .debug_selector(|| format!("sheet-keys-{keys}"))
            .on_children_prepainted(self.probe.children(format!("keys:{keys}")))
            .w(px(self.key_col))
            .flex_none()
            .mr(px(5.))
            .flex()
            .justify_end()
            .whitespace_nowrap()
            .text_color(ink.foreground);
        if run.is_some() {
            return column.child(washed(keys, run, lifted, ink.wash14, 0.));
        }
        for (index, key) in keys.split(" / ").enumerate() {
            if index > 0 {
                column = column.child(div().text_color(ink.muted).child(" / "));
            }
            column = column.child(SharedString::from(key.to_owned()));
        }
        column
    }

    /// The groups split into two columns at the first group that would pass half the rows, each faded at its own foot.
    pub(super) fn columns(
        &self,
        measured: &Measured,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let catalog = &self.sheet.catalog;
        let groups = self.sheet.groups();
        let last = [0, 1].map(|side| groups.iter().rposition(|(on, ..)| *on == side));
        let mut columns: [Vec<AnyElement>; 2] = [Vec::new(), Vec::new()];
        for (index, (side, group, rows)) in groups.iter().enumerate() {
            let side = *side;
            let label = caps::heading(&catalog.tr(group.label_key), catalog.language());
            columns[side].push(
                div()
                    .h(px(HEAD_SLOT))
                    .flex_none()
                    .flex()
                    .items_end()
                    .pb(px(2.))
                    .line_height(px(16.))
                    .text_color(ink.muted)
                    .child(spaced(&label, 1.))
                    .into_any_element(),
            );
            for (at, row) in rows.iter().enumerate() {
                let line = div()
                    .h(px(KEY_ROW))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .child(self.keys(self.sheet.cap(&row.keys), None, false, ink))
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
                    .child(Self::fade(side, cut, ink)),
                None => column.child(rows),
            });
        }
        self.body(grid, cx).id("sheet-rest")
    }

    /// The 18px fade over a column's cut, as each clipped menu ends to say it scrolls.
    fn fade(side: usize, cut: f32, ink: &Ink) -> Div {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(cut - COLUMN_FADE))
            .h(px(COLUMN_FADE))
            .debug_selector(move || format!("sheet-fade-{side}"))
            .bg(linear_gradient(
                180.,
                linear_color_stop(ink.surface.opacity(0.), 0.),
                linear_color_stop(ink.surface, 1.),
            ))
    }

    /// The ranked rows at the card's full width: the keyboard hit with its run bold, a dead row dimmed with its reason.
    pub(super) fn results(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let edge = if self.results_focus.is_focused(window) {
            ink.controls.focus
        } else {
            ink.controls.rail_quiet
        };
        let catalog = &self.sheet.catalog;
        let query = &self.sheet.query;
        let hover = crate::list::hover_wash::HoverWash::on(cx);
        let focused = ink.focused_row();
        let rows = self.sheet.ranked.iter().enumerate().map(|(index, row)| {
            let lifted = index == self.sheet.cursor;
            let ink = if lifted { &focused } else { ink };
            let label = row.label.resolve(catalog);
            let label_run = match_of(&label, query).map(|run| (run.start, run.length));
            let keys = self.sheet.result_keys(index);
            let key_run = if label_run.is_none() {
                match_of(keys, query).map(|run| (run.start, run.length))
            } else {
                None
            };
            let place = row.where_.resolve(catalog);
            let reason = row.reason.resolve(catalog);
            let dim = |piece: Div| {
                if row.disabled {
                    piece.text_color(ink.muted)
                } else {
                    piece
                }
            };
            let mut wording = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .whitespace_nowrap()
                .child(washed(&label, label_run, lifted, ink.wash14, 0.));
            if !place.is_empty() {
                wording = wording.child(div().text_color(ink.muted).child(SharedString::from(
                    format!(" {}", catalog.tr_args("settings.sheet.in", &[&place])),
                )));
            }
            let line = div()
                .id(("sheet-result", index))
                .h(px(KEY_ROW))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(GAP))
                .mx(px(3.))
                .px(px(PAD - 3.))
                .whitespace_nowrap();
            let line =
                crate::controls::focus_row_edge(line, ink.controls, 0., lifted.then_some(edge));
            crate::controls::hover_row(line, ink.controls, lifted, hover)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.sheet.click(index);
                    view.flush(cx);
                }))
                .child(dim(self.keys(keys, key_run, lifted, ink)))
                .child(dim(wording))
                .when(row.disabled && !reason.is_empty(), |line| {
                    line.child(
                        div()
                            .flex_none()
                            .text_color(ink.muted)
                            .child(SharedString::from(reason)),
                    )
                })
        });
        self.body(div().flex().flex_col().children(rows), cx)
            .mx(px(-PAD))
            .id("sheet-results")
            .when(!self.sheet.ranked.is_empty(), |body| {
                body.track_focus(&self.results_focus)
            })
    }
}
