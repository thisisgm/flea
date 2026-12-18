//! A choice row: a few plain options sit in a well beside the label; more, or color dots, wrap in a well under it.
use super::{AnyRow, Effect, PluginsPane};
use crate::g2::plugin_settings::mark::{metrics as m, value as row_value};
use crate::g2::plugin_settings::recipe::{corners, Well};
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{div, prelude::*, px, rgb, Context, Div, Hsla, SharedString, Stateful};

/// Up to this many options without color dots keep the one-line segment.
pub(crate) const INLINE_CHIPS: usize = 4;

/// True when a choice draws its options as a wrapping grid under its label line.
pub(crate) fn wraps(values: usize, swatches: &[Option<u32>]) -> bool {
    values > INLINE_CHIPS || swatches.iter().any(Option::is_some)
}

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
        let wrapped = wraps(values.len(), swatches);
        let well = t.well();
        let well_corner = px(corners(self.radius).0);
        let chips = values
            .iter()
            .zip(labels)
            .enumerate()
            .map(|(n, (value, text))| {
                let dot = swatches.get(n).copied().flatten();
                let on = value == selected;
                // A grid option keeps its whole label and wraps to the next line; one wider than the pane shortens.
                self.chip(index, (n, text.as_str()), dot, (on, cursor), &well, cx)
                    .when(wrapped, |chip| chip.flex_none().max_w_full().min_w_0())
            });
        let body = if wrapped {
            let at = values.iter().position(|v| v == selected);
            let shown = at.and_then(|at| labels.get(at)).map_or("", String::as_str);
            let dot = at.and_then(|at| swatches.get(at).copied().flatten());
            let head = div()
                .h(px(self.scale().row))
                .flex()
                .items_center()
                .gap(self.px(m::GAP))
                .child(self.slot(glyph, m::ROW_GLYPH, ""))
                .child(self.label(label, t.fg))
                .children(dot.map(|rgb| self.swatch(rgb, t.row_ground(cursor))))
                .child(row_value(shown, t.muted));
            let grid = div().relative();
            #[cfg(test)]
            let grid = self.probe.attach(grid, format!("grid:{index}"));
            // The well aligns with the label column. Space around and between the options picks nothing:
            // only an option's own click picks it.
            let grid = grid
                .id(("st2-grid", index))
                .pl(self.px(m::SLOT + m::GAP))
                .pb(self.px(m::GRID_BELOW))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(self.px(m::CHIP_GAP))
                        .gap_y(self.px(m::CHIP_LINE_GAP))
                        .p(self.px(m::WELL_INSET))
                        .bg(well.ground)
                        .rounded(well_corner)
                        .children(chips),
                )
                .on_click(|_, _, cx| cx.stop_propagation());
            self.block(index).child(head).child(grid)
        } else {
            self.line(index)
                .child(self.slot(glyph, m::ROW_GLYPH, ""))
                .child(self.label(label, t.fg))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .flex_shrink(1.)
                        .gap(self.px(m::WELL_GAP))
                        .p(self.px(m::WELL_INSET))
                        .bg(well.ground)
                        .rounded(well_corner)
                        .children(chips),
                )
        };
        self.interactive(body, index, cursor, *available, cx)
            .when(!available, |row| row.opacity(m::DISABLED))
    }

    // The row box without a fixed height: a label line and the well under it, measured as one row.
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

    // A sample keeps its manifest color: square at a zero radius, round otherwise, with an inner keyline
    // only where it blends into the ground under it. No ring is drawn around it.
    fn swatch(&self, rgb_hex: u32, ground: Hsla) -> Div {
        let sample = div()
            .size(self.px(m::SWATCH))
            .flex_none()
            .bg(rgb(rgb_hex))
            .when(self.radius > 0., |sample| sample.rounded_full());
        match self.tokens.keyline(rgb_hex, ground) {
            Some(ink) => sample.border_1().border_color(ink),
            None => sample,
        }
    }

    // One option: its color dot when it has one, then its whole label; a click picks it. The picked option is a
    // lifted pill with bright ink; the others are transparent on the well. No border or ring is drawn.
    // The cursor row's options and every picked option record their boxes, with no pointer listeners, so a key
    // that enters or moves along a row can reveal the picked option from the latest frame.
    fn chip(
        &self,
        index: usize,
        (n, text): (usize, &str),
        dot: Option<u32>,
        (on, cursor): (bool, bool),
        well: &Well,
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
        let hover = well.hover;
        crate::accessibility::button(chip, text.to_owned(), Some(on), self.page.stops(index))
            .h(self.px(m::CHIP))
            .min_w(self.px(m::CHIP))
            .px(self.px(m::CHIP_PAD))
            .flex()
            .items_center()
            .justify_center()
            .gap(self.px(m::SWATCH_GAP))
            .text_size(self.input_typeface.caption)
            .text_color(if on { well.on } else { well.idle })
            .rounded(px(corners(self.radius).1))
            .when(on, |chip| chip.bg(well.pill))
            .when(!on, |chip| chip.hover(move |style| style.bg(hover)))
            .children(dot.map(|rgb| self.swatch(rgb, if on { well.pill } else { well.ground })))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(text.to_owned())),
            )
            .on_click(cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.page.pick_option(index, n, pane.wire.as_ref());
                pane.after(Effect::None, cx);
            }))
    }
}
