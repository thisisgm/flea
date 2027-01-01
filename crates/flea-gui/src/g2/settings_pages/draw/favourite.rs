//! The Favorites line with its remove target, and the grip it shares with the Columns page.
use super::super::marks::inherited_mark;
use super::*;
use gpui::{MouseButton, MouseDownEvent};

impl Rows<'_> {
    pub(super) fn favourite(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let error = !row.error.is_empty();
        let shown = if row.display.is_empty() {
            row.value.resolve(&self.view.panel.catalog)
        } else {
            row.display.clone()
        };
        let index = line.index;
        let colors = ink.controls;
        let width = self.view.panel.pane.0;
        base.flex()
            .items_center()
            .gap(self.px(GAP))
            .px(self.px(PAD_X))
            .child(
                div()
                    .w(self.px(MARK_SLOT))
                    .flex()
                    .justify_center()
                    .child(mark(
                        if row.glyph.is_empty() {
                            "folder"
                        } else {
                            row.glyph
                        },
                        self.s().of(g::ROW_MARK),
                        if error { ink.error } else { ink.muted_frame },
                    )),
            )
            .child(self.label(line, if error { ink.error } else { ink.foreground }, false))
            .child(
                div()
                    .max_w(px(width * 0.46))
                    .text_size(self.view.typeface.caption)
                    .text_color(if error { ink.error } else { ink.muted })
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .text_right()
                    .child(SharedString::from(shown)),
            )
            .child(
                div().flex().flex_none().child(self.grip(line, cx)).child(
                    self.row_control(
                        index,
                        &row.id,
                        "remove",
                        self.remove_button(
                            self.plate(
                                "settings-remove",
                                index,
                                "x",
                                (colors.urgent.opacity(0.16), colors.urgent_label),
                            )
                            .relative(),
                            line,
                            cx,
                        )
                        .when(!self.view.choice_menu.opened(), |button| {
                            crate::controls::tooltip(
                                button,
                                self.view.panel.catalog.tr("places.favorite.remove"),
                            )
                        }),
                    ),
                ),
            )
    }

    /// A favourite's or a column's grip: the press is held until the button comes up anywhere in the window, which drops the row there.
    pub(super) fn grip(&self, line: &Line<'_>, cx: &mut Context<SettingsView>) -> Div {
        let colors = self.ink.controls;
        let hover = (colors.hover_fill, colors.hover_ink);
        let grip = self
            .plate("settings-grip", line.index, "list", hover)
            .when_some(line.index, |grip, index| {
                grip.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                        let y = view.content_y(event.position.y);
                        view.panel.hold_grip(index, y);
                        cx.stop_propagation();
                    }),
                )
            });
        self.row_control(line.index, &line.row.id, "drag", grip)
    }

    pub(super) fn plate(
        &self,
        id: &'static str,
        index: Option<usize>,
        glyph: &'static str,
        hover: (gpui::Hsla, gpui::Hsla),
    ) -> gpui::Stateful<Div> {
        crate::controls::button_plate(
            div().id((id, index.unwrap_or(0))),
            self.corner(),
            self.ink.row_icon(self.ink.controls.idle, 3.5),
            hover,
        )
        .size(px(self.s().action_slot()))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(inherited_mark(glyph, self.s().even(18.)))
    }

    /// A grip or remove control reports its centre to the settings reader only while its row shows it.
    pub(super) fn row_control(
        &self,
        index: Option<usize>,
        row: &str,
        part: &str,
        control: gpui::Stateful<Div>,
    ) -> Div {
        let wrap = div().relative().child(control);
        match index {
            Some(_) => self.view.probe.attach(wrap, format!("{row}:{part}")),
            None => wrap,
        }
    }
}
