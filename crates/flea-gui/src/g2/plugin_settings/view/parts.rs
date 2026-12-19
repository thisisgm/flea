//! Plugin row controls share the Settings text scale and the row's hit geometry.
use super::{AnyRow, Effect, PluginsPane};
use crate::g2::plugin_settings::mark::{heading, metrics as m, tracked, Mark};
use gpui::{div, prelude::*, px, Context, Div, Hsla, SharedString, Stateful};

impl PluginsPane {
    // Keyboard focus wins when the pointer rests on the same row.
    pub(super) fn interactive(
        &self,
        row: Stateful<Div>,
        index: usize,
        cursor: bool,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyRow {
        if !live {
            return row;
        }
        let row = crate::controls::focus_row(row, self.tokens.controls, 0., cursor);
        crate::controls::hover_row(
            row,
            self.tokens.controls,
            cursor,
            crate::list::hover_wash::HoverWash::on(cx),
        )
        .on_click(cx.listener(move |pane, _, _, cx| {
            let effect = pane.page.click(index, pane.wire.as_ref());
            pane.after(effect, cx);
        }))
    }

    pub(super) fn line(&self, index: usize) -> Stateful<Div> {
        let row = self
            .probe
            .attach(div(), format!("row:{}", self.page.rows()[index].id()))
            .relative();
        #[cfg(test)]
        let row = crate::g2::plugin_settings::fact_tests::measure(row, index, self.probe.clone());
        row.id(("st2-row", index))
            .h(px(self.scale().row))
            .flex()
            .items_center()
            .gap(self.px(m::GAP))
            .px(self.px(m::PAD_X))
            .text_size(self.input_typeface.body)
            .whitespace_nowrap()
    }

    pub(super) fn label(&self, text: &str, ink: Hsla) -> Div {
        div()
            .flex_1()
            .min_w(self.input_typeface.body * crate::g2::settings_pages::geometry::LABEL_FLOOR)
            .overflow_hidden()
            .text_ellipsis()
            .text_color(ink)
            .child(SharedString::from(text.to_string()))
    }

    pub(super) fn checkbox(&self, on: bool, index: usize) -> Stateful<Div> {
        let colors = self.tokens.controls;
        crate::controls::checkbox(colors, self.radius, self.px(m::BOX), on)
            .id(("st2-box", index))
            .when(on, |shape| {
                shape.child(Mark::tick(colors.on_accent, self.scale().of(m::TICK)))
            })
    }

    pub(super) fn switch(&self, on: bool, index: usize) -> Stateful<Div> {
        crate::controls::switch(self.tokens.controls, self.radius, self.px(m::BOX), on)
            .id(("st2-box", index))
    }

    pub(super) fn slot(&self, glyph: &str, size: f32, mark_path: &str) -> Div {
        let size = self.scale().of(size);
        let ink = self.tokens.muted_frame;
        let owned = self
            .marks
            .get(mark_path)
            .cloned()
            .flatten()
            .map(|data| Mark::owned(mark_path, data, size, ink));
        div()
            .w(self.px(m::SLOT))
            .h(self.px(m::BOX))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(owned.or_else(|| Mark::named(glyph, size, ink)))
    }

    pub(super) fn heading(
        &self,
        label: &str,
        switch: Option<bool>,
        action: Option<&str>,
        index: usize,
        cursor: bool,
        cx: &mut Context<Self>,
    ) -> AnyRow {
        let (t, first) = (&self.tokens, index == 0);
        let heading = heading(
            label,
            &self.probe,
            self.page.rows()[index].id(),
            self.scale(),
        );
        let top = self.px(if first {
            m::FIRST_HEADING_TOP
        } else {
            m::HEADING_TOP
        });
        let bottom = px(self.scale().line(m::HEADING_BOTTOM));
        let mut row = div()
            .id(("st2-row", index))
            .flex()
            .items_center()
            .px(self.px(m::PAD_X))
            .py(bottom)
            .mt((top - bottom).max(px(0.)))
            .line_height(gpui::relative(1.2))
            .text_size(self.input_typeface.caption)
            .text_color(t.muted)
            .child(heading)
            .child(div().flex_1());
        if let Some(on) = switch {
            let word = self.page.catalog().tr(if on {
                "plugins.switch.on"
            } else {
                "plugins.switch.off"
            });
            row = super::toggle_target(row, label, on, true, cursor).child(
                div()
                    .flex()
                    .items_center()
                    .gap(self.px(m::GAP))
                    .h(self.px(14.))
                    .child(tracked(&word, self.scale().line(m::TRACKING)))
                    .child(self.switch(on, index)),
            );
        }
        // The Pinned heading's action greys with the Shelf it pins into.
        let live = self.page.stops(index);
        if let Some(action) = action {
            let [rest, hover, ..] = t.controls.secondary;
            let label_ink = |fill| {
                crate::palette::on_ground(t.controls.bright, crate::palette::color(fill), 4.6)
            };
            let base = div().id("st2-heading-action").bg(rest);
            let action_plate = if live {
                crate::controls::button_plate(
                    base,
                    self.radius,
                    label_ink(rest),
                    (hover, label_ink(hover)),
                )
            } else {
                base.rounded(px(crate::controls::radius(self.radius, 5.)))
                    .text_color(label_ink(rest))
                    .opacity(m::DISABLED)
            };
            row = row.child(
                action_plate
                    .flex()
                    .items_center()
                    .gap(self.px(m::ACTION_GAP))
                    .h(self.px(14.))
                    .px(self.px(6.))
                    .children(Mark::named(
                        "plus",
                        self.scale().of(m::ACTION_GLYPH),
                        label_ink(rest),
                    ))
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(action.to_string())),
                    ),
            );
        }
        self.probe
            .attach(div(), format!("row:{}", self.page.rows()[index].id()))
            .id(("st2-heading", index))
            .flex()
            .flex_col()
            .when(!first, |group| {
                group
                    .mt(self.px(m::HEADING_GAP))
                    .child(div().h(px(1.)).flex_none().bg(t.rule()))
            })
            .child(self.interactive(row, index, cursor, live, cx))
    }

    pub(super) fn chevron(&self) -> Option<Mark> {
        let mirrored =
            crate::locale_geometry::Direction::from_locale(self.page.catalog().locale()).is_rtl();
        Mark::named(
            crate::locale_geometry::trailing_chevron(mirrored),
            self.scale().of(m::CHEVRON),
            self.tokens.muted_frame,
        )
    }

    pub(super) fn chips(
        &self,
        index: usize,
        values: &[String],
        labels: &[String],
        selected: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.tokens;
        let available = self.page.stops(index);
        let track = crate::controls::SegmentedTrack {
            colors: t.controls,
            corner: self.radius,
        };
        track
            .well()
            .flex_shrink(1.)
            .children(
                values
                    .iter()
                    .zip(labels)
                    .enumerate()
                    .map(|(n, (value, label))| {
                        let on = value == selected;
                        let chip = div().id(("st2-chip", index * 64 + n));
                        let chip =
                            crate::accessibility::button(chip, label.clone(), Some(on), available);
                        track
                            .option(chip, on, available)
                            .h(self.px(m::CHIP))
                            .min_w(self.px(m::CHIP))
                            .px(self.px(m::CHIP_PAD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(self.input_typeface.caption)
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(label.clone())),
                            )
                            .on_click(cx.listener(move |pane, _, _, cx| {
                                cx.stop_propagation();
                                pane.page.pick_option(index, n, pane.wire.as_ref());
                                pane.after(Effect::None, cx);
                            }))
                    }),
            )
    }

    // A number row's minus or plus: a chip-sized square that moves the value one step, greyed at its end.
    pub(super) fn step_button(
        &self,
        index: usize,
        up: bool,
        live: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.tokens;
        let glyph = if up { "plus" } else { "minus" };
        let button = div()
            .id(("st2-step", index * 2 + usize::from(up)))
            .size(self.px(m::CHIP))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(Mark::named(glyph, self.scale().of(m::ACTION_GLYPH), t.fg));
        let button = crate::controls::dialog_button(
            button,
            t.controls,
            self.radius,
            flea::ui_logic_file_ops::card::ButtonState {
                disabled: !live,
                ..Default::default()
            },
        );
        crate::accessibility::button(button, if up { "+" } else { "-" }, None, live).on_click(
            cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.page.nudge(index, up, pane.wire.as_ref());
                pane.after(Effect::None, cx);
            }),
        )
    }
}
