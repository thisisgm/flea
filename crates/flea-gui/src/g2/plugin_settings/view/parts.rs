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
        let hover = self.tokens.hover();
        row.when(cursor, |row| row.bg(self.tokens.accent.opacity(0.18)))
            .when(
                !cursor && crate::list::hover_wash::HoverWash::on(cx),
                |row| row.hover(move |style| style.bg(hover)),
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

    pub(super) fn checkbox(&self, on: bool, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = &self.tokens;
        let frame = div()
            .id(("st2-box", index))
            .size(self.px(m::BOX))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .border(self.px(m::BOX_BORDER))
            .rounded(px(self.radius / 2.))
            .border_color(if on { t.fg } else { t.muted_frame })
            .on_click(cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.page.toggle(index, pane.wire.as_ref());
                cx.notify();
            }));
        if on {
            frame
                .bg(t.fg)
                .child(Mark::tick(t.surface, self.scale().of(m::TICK)))
        } else {
            frame
        }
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
        let mut row = self
            .probe
            .attach(div(), format!("row:{}", self.page.rows()[index].id()))
            .relative()
            .id(("st2-row", index))
            .flex()
            .items_center()
            .px(self.px(m::PAD_X))
            .pt(self.px(if first {
                m::FIRST_HEADING_TOP
            } else {
                m::HEADING_TOP
            }))
            .pb(px(self.scale().line(m::HEADING_BOTTOM)))
            .line_height(gpui::relative(1.2))
            .text_size(self.input_typeface.caption)
            .text_color(t.muted)
            .child(heading)
            .child(div().flex_1());
        if !first {
            row = row
                .mt(self.px(m::HEADING_GAP))
                .border_t_1()
                .border_color(t.rule());
        }
        if let Some(on) = switch {
            let word = self.page.catalog().tr(if on {
                "plugins.switch.on"
            } else {
                "plugins.switch.off"
            });
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(self.px(m::GAP))
                    .h(self.px(14.))
                    .child(tracked(&word, self.scale().line(m::TRACKING)))
                    .child(self.checkbox(on, index, cx)),
            );
        }
        if let Some(action) = action {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(self.px(m::ACTION_GAP))
                    .h(self.px(14.))
                    .text_color(t.fg)
                    .children(Mark::named("plus", self.scale().of(m::ACTION_GLYPH), t.fg))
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
        self.interactive(row, index, cursor, switch.is_some() || action.is_some(), cx)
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
        let radius = self.radius;
        div()
            .flex()
            .min_w_0()
            .flex_shrink(1.)
            .gap(self.px(m::CHIP_GAP))
            .children(
                values
                    .iter()
                    .zip(labels)
                    .enumerate()
                    .map(|(n, (value, label))| {
                        let on = value == selected;
                        let value = value.clone();
                        div()
                            .id(("st2-chip", index * 64 + n))
                            .h(self.px(m::CHIP))
                            .min_w(self.px(m::CHIP))
                            .px(self.px(m::CHIP_PAD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(self.input_typeface.caption)
                            .text_color(if on { t.fg } else { t.muted })
                            .border_1()
                            .border_color(if on { t.fg } else { t.frame() })
                            .rounded(px(radius))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(label.clone())),
                            )
                            .on_click(cx.listener(move |pane, _, _, cx| {
                                cx.stop_propagation();
                                pane.page.pick(index, &value, pane.wire.as_ref());
                                pane.after(Effect::None, cx);
                            }))
                    }),
            )
    }
}
