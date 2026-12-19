//! Plugin row controls share the Settings text scale and the row's hit geometry.
use super::{AnyRow, Effect, PluginsPane};
use crate::g2::plugin_settings::mark::{heading, metrics as m, tracked, Mark};
use gpui::{div, prelude::*, px, Context, Div, Hsla, SharedString, Stateful};

impl PluginsPane {
    // Keyboard focus wins when the pointer rests on the same row. Focus is a quiet ground and one 2 px edge
    // beside the whole row, a wrapped choice's header and well included; the leading corners stay square.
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
        let trailing = px(crate::g2::plugin_settings::recipe::corners(self.radius).1);
        row.rounded_tr(trailing)
            .rounded_br(trailing)
            .when(cursor, |row| {
                row.bg(self.tokens.focus_ground()).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(crate::g2::plugin_settings::recipe::FOCUS_EDGE))
                        .bg(self.tokens.focus_edge()),
                )
            })
            .when(
                !cursor && crate::list::hover_wash::HoverWash::on(cx),
                |row| row.hover(move |style| style.bg(hover)),
            )
            .on_click(cx.listener(move |pane, _, window, cx| {
                if pane.opens_menu(index) {
                    return pane.open_menu(index, window, cx);
                }
                let effect = pane.page.click(index, pane.wire.as_ref());
                pane.after(effect, cx);
            }))
    }

    /// The label column's offset from the rail: the mark column and its gap on a gutter page, else nothing.
    pub(super) fn indent(&self) -> gpui::Pixels {
        let s = self.scale();
        px(if self.page.gutter() {
            s.of(m::SLOT) + s.of(m::GAP)
        } else {
            0.
        })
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
            .border_color(if on { t.fg } else { t.muted_frame });
        if on {
            frame
                .bg(t.fg)
                .child(Mark::tick(t.surface, self.scale().of(m::TICK)))
        } else {
            frame
        }
    }

    // A page without marks draws no mark column at all, so its labels start on the headings' edge.
    pub(super) fn slot(&self, glyph: &str, size: f32, mark_path: &str) -> Option<Div> {
        if !self.page.gutter() {
            return None;
        }
        let size = self.scale().of(size);
        let ink = self.tokens.muted_frame;
        let owned = self
            .marks
            .get(mark_path)
            .cloned()
            .flatten()
            .map(|data| Mark::owned(mark_path, data, size, ink));
        let slot = div()
            .w(self.px(m::SLOT))
            .h(self.px(m::BOX))
            .flex_none()
            .flex()
            .items_center()
            .justify_center();
        Some(slot.children(owned.or_else(|| Mark::named(glyph, size, ink))))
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
        let id = self.page.rows()[index].id();
        let heading = heading(label, &self.probe, id, self.scale());
        // The focus band wraps the title and its control evenly; the space above it and the rule sit outside.
        let band = self.scale().line(m::HEADING_BOTTOM);
        let top = self.scale().of(if first {
            m::FIRST_HEADING_TOP
        } else {
            m::HEADING_TOP
        });
        let mut row = self
            .probe
            .attach(div(), format!("band:{id}"))
            .relative()
            .id(("st2-head", index))
            .flex()
            .items_center()
            .px(self.px(m::PAD_X))
            .py(px(band))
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
                    .child(self.checkbox(on, index)),
            );
        }
        // The Pinned heading's action greys with the Shelf it pins into.
        let live = self.page.stops(index);
        let outer = self
            .probe
            .attach(div(), format!("row:{id}"))
            .id(("st2-row", index))
            .flex()
            .flex_col()
            .pt(px((top - band).max(0.)))
            .when(!first, |outer| {
                outer
                    .mt(self.px(m::HEADING_GAP))
                    .border_t_1()
                    .border_color(t.rule())
            });
        if let Some(action) = action {
            row = row.child(
                div()
                    .when(!live, |action| action.opacity(m::DISABLED))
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
        outer.child(self.interactive(row, index, cursor, live, cx))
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
            .border_1()
            .border_color(t.frame())
            .rounded(px(
                crate::g2::plugin_settings::recipe::corners(self.radius).1
            ))
            .when(!live, |b| b.opacity(m::DISABLED))
            .children(Mark::named(glyph, self.scale().of(m::ACTION_GLYPH), t.fg));
        crate::accessibility::button(button, if up { "+" } else { "-" }, None, live).on_click(
            cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.page.nudge(index, up, pane.wire.as_ref());
                pane.after(Effect::None, cx);
            }),
        )
    }
}
