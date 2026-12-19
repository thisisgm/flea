//! The Favorites line and its drag and remove targets.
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
        let icon = ink.row_icon(colors.idle, 3.5);
        let button = |id: &'static str, glyph: &'static str, hover| {
            crate::controls::button_plate(
                div().id((id, index.unwrap_or(0))),
                self.corner(),
                icon,
                hover,
            )
            .h(px(self.s().even(24.)))
            .w(px(self.s().even(18.)))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(inherited_mark(glyph, self.s().even(18.)))
        };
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
                div()
                    .flex()
                    .flex_none()
                    .child(
                        self.favourite_control(
                            index,
                            &row.id,
                            "drag",
                            button(
                                "settings-grip",
                                "list",
                                (colors.hover_fill, colors.hover_ink),
                            )
                            .when_some(index, |grip, index| {
                                // The press is held until the button comes up anywhere in the window, which counts the rows passed.
                                grip.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                                        view.panel.grip =
                                            Some((index, f32::from(event.position.y)));
                                        cx.stop_propagation();
                                    }),
                                )
                            }),
                        ),
                    )
                    .child(self.favourite_control(
                        index,
                        &row.id,
                        "remove",
                        self.remove_button(
                            button(
                                "settings-remove",
                                "x",
                                (colors.urgent.opacity(0.16), colors.urgent_label),
                            ),
                            line,
                            cx,
                        ),
                    )),
            )
    }

    /// A grip or remove control reports its centre to the settings reader only while its row shows it.
    fn favourite_control(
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
