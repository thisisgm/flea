//! A choice row: a few plain options sit in a well beside the label, a long list shows its pick and a chevron at
//! the right rail and opens a menu, and color dots line up as one borderless strip under the label line.
use super::{AnyRow, PluginsPane};
use crate::controls::SegmentedTrack;
use crate::g2::plugin_settings::dropdown::{look, Look};
use crate::g2::plugin_settings::mark::{metrics as m, swatch_metrics, value as row_value, Mark};
use crate::g2::plugin_settings::recipe::{corners, pill_radius};
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{div, prelude::*, px, rgb, Context, Div, Hsla, SharedString, Stateful};

impl PluginsPane {
    pub(super) fn choice_row(
        &self,
        index: usize,
        row: &Row,
        cursor: bool,
        cx: &mut Context<Self>,
    ) -> AnyRow {
        let t = self.tokens;
        let Row::Choice {
            label,
            glyph,
            values,
            labels,
            swatches,
            selected,
            available,
            ..
        } = row
        else {
            return self.line(index);
        };
        let at = values.iter().position(|v| v == selected);
        let shown = at.and_then(|at| labels.get(at)).map_or("", String::as_str);
        let body = match look(values.len(), swatches) {
            Look::Inline => {
                let track = SegmentedTrack {
                    colors: t.controls,
                    corner: self.radius,
                };
                let chips = values
                    .iter()
                    .zip(labels)
                    .enumerate()
                    .map(|(n, (value, text))| {
                        self.chip(
                            index,
                            (n, text.as_str()),
                            (value == selected, cursor),
                            &track,
                            cx,
                        )
                    });
                self.control_line(index)
                    .children(self.slot(glyph, m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .child(
                        track
                            .well()
                            .flex_shrink(1.)
                            .p(self.px(m::WELL_INSET))
                            .gap(self.px(m::WELL_GAP))
                            .children(chips),
                    )
            }
            Look::Menu => {
                let row = self
                    .line(index)
                    .children(self.slot(glyph, m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .child(self.trigger(index, shown));
                crate::accessibility::button(row, format!("{label}: {shown}"), None, *available)
                    .when(*available && cursor, |row| row.aria_active_descendant())
            }
            Look::Swatches => {
                let head = div()
                    .h(px(self.scale().row))
                    .flex()
                    .items_center()
                    .gap(self.px(m::GAP))
                    .children(self.slot(glyph, m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .child(row_value(shown, t.muted));
                let ground = t.row_ground(cursor);
                let cells = values
                    .iter()
                    .zip(labels)
                    .enumerate()
                    .map(|(n, (value, text))| {
                        let dot = swatches.get(n).copied().flatten();
                        self.cell(
                            index,
                            (n, text),
                            dot,
                            (value == selected, cursor),
                            ground,
                            cx,
                        )
                    });
                let strip = div().relative();
                #[cfg(test)]
                let strip = self.probe.attach(strip, format!("strip:{index}"));
                // The strip spans the label column to the right rail. Space between the cells picks nothing:
                // only a cell's own click picks it.
                let strip = strip
                    .id(("st2-strip", index))
                    .mt(-self.px(m::ACCENT_TUCK))
                    .pl(self.indent())
                    .pb(self.px(m::GRID_BELOW))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_x(self.px(m::WELL_GAP))
                            .gap_y(self.px(m::CHIP_LINE_GAP))
                            .children(cells),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation());
                self.block(index).child(head).child(strip)
            }
        };
        self.interactive(body, index, cursor, *available, cx)
            .when(!available, |row| row.opacity(m::DISABLED))
    }

    // The row box without a fixed height: a label line and the strip under it, measured as one row.
    fn block(&self, index: usize) -> Stateful<Div> {
        self.probe
            .attach(div(), format!("row:{}", self.page.rows()[index].id()))
            .relative()
            .id(("st2-row", index))
            .flex()
            .flex_col()
            .px(self.px(m::PAD_X))
            .text_size(self.input_typeface.body)
            .whitespace_nowrap()
    }

    // A menu choice's pick and chevron end on the right rail; the row carries the focus wash.
    fn trigger(&self, index: usize, shown: &str) -> Div {
        let t = self.tokens;
        self.probe
            .attach(div(), format!("trigger:{index}"))
            .flex()
            .items_center()
            .min_w_0()
            .flex_shrink(1.)
            .gap(self.px(m::TRIGGER_GAP))
            .py(self.px(m::WELL_INSET))
            .child(row_value(shown, t.fg))
            .children(Mark::trailing_chevron(
                "chevron-down",
                self.scale().of(m::DROP_CHEVRON),
                t.muted_frame,
                3.,
            ))
    }

    // One cell of a swatch strip: its borderless color, or the Default mark, on a chip-sized cell. The pick is the
    // cell's stepped ground alone: no border, ring or underline on the cell or its swatch. A click picks it.
    // The cursor row's cells and the picked one record their boxes, so a key can reveal the pick from the latest frame.
    fn cell(
        &self,
        index: usize,
        (n, text): (usize, &str),
        dot: Option<u32>,
        (on, cursor): (bool, bool),
        ground: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.tokens;
        let cell = div().relative();
        #[cfg(test)]
        let cell = self.probe.masked(cell, &format!("chip-all:{index}:{n}"));
        let cell = if cursor || on {
            self.probe.masked(cell, &format!("chip:{index}:{n}"))
        } else {
            cell
        };
        let cell = cell.id(("st2-chip", index * 64 + n));
        let (side, pad) = swatch_metrics(self.scale());
        let sample = match dot {
            Some(hex) => div()
                .size(px(side))
                .flex_none()
                .bg(rgb(hex))
                .when(self.radius > 0., |sample| sample.rounded_full()),
            None => div().size(px(side)).flex_none().children(Mark::named(
                "contrast",
                side,
                if on {
                    crate::palette::control_ink(t.lifted(ground), t.fg)
                } else {
                    t.muted_frame
                },
            )),
        };
        #[cfg(test)]
        let sample = self.probe.masked(sample, &format!("swatch:{index}:{n}"));
        let hover = t.hover();
        crate::accessibility::button(cell, text.to_owned(), Some(on), self.page.stops(index))
            // GPUI snaps space-between positions at layout. Integer padding keeps both edges in step.
            .size(px(side + 2. * pad))
            .p(px(pad))
            .flex_none()
            .rounded(px(corners(self.radius).1))
            .when(on, |cell| cell.bg(t.lifted(ground)))
            .when(!on && self.page.stops(index), |cell| {
                cell.hover(move |style| style.bg(hover))
            })
            .when(self.page.stops(index), |cell| {
                cell.active(move |style| style.bg(t.controls.focus))
            })
            .child(sample)
            .on_click(cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.pick_option(index, n, cx);
            }))
    }

    // One option of a segment: its label; a click picks it. The picked option is a lifted pill with bright ink;
    // the others are transparent on the well. No border or ring is drawn.
    // The cursor row's options and every picked option record their boxes, with no pointer listeners, so a key
    // that enters or moves along a row can reveal the picked option from the latest frame.
    fn chip(
        &self,
        index: usize,
        (n, text): (usize, &str),
        (on, cursor): (bool, bool),
        track: &SegmentedTrack,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let chip = div().relative();
        #[cfg(test)]
        let chip = self.probe.masked(chip, &format!("chip-all:{index}:{n}"));
        let chip = if cursor || on {
            self.probe.masked(chip, &format!("chip:{index}:{n}"))
        } else {
            chip
        };
        let chip = chip.id(("st2-chip", index * 64 + n));
        let live = self.page.stops(index);
        let chip = crate::accessibility::button(chip, text.to_owned(), Some(on), live);
        track
            .option(chip, on, live)
            .h(px(self.scale().even(m::CHIP)))
            .min_w(self.px(m::CHIP))
            .px(self.px(m::CHIP_PAD))
            .py(px(0.))
            .rounded(px(pill_radius(self.radius, self.scale().of(m::WELL_INSET))))
            .text_size(self.input_typeface.caption)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(text.to_owned())),
            )
            .on_click(cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.pick_option(index, n, cx);
            }))
    }
}
