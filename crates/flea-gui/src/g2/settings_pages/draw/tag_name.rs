//! Editable global tag name row inside Settings > Places with circular colour dot, reset slot, and inline conflict error (#340).
use super::super::input::Field;
use super::*;
use flea::ui_logic_rail_places::tags;
use gpui::{MouseButton, MouseDownEvent, Window};

impl Rows<'_> {
    pub(super) fn tag_name(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        window: &Window,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let colors = ink.controls;
        let slot = row.index.min(6);
        let mut dot_ink = if line.lifted {
            ink.focused_tags()[slot]
        } else {
            ink.tags[slot]
        };
        dot_ink.a = 1.;
        let default_name = self.text(row);
        let custom_name = row.value.resolve(&self.view.panel.catalog);
        let customized = !custom_name.is_empty();
        let editing = line.index.is_some()
            && self
                .view
                .panel
                .tag_edit
                .as_ref()
                .is_some_and(|edit| edit.index == slot);
        let error = line
            .index
            .and_then(|_| self.view.panel.tag_error(slot))
            .map(str::to_owned);
        let field_w = px((self.view.panel.pane.0 * 0.44).max(140.));

        let editor_or_value: Div =
            if editing {
                let focused = self.view.focus.is_focused(window) && window.is_window_active();
                let field_h = px(self.s().of(g::FIELD_H).max(crate::controls::HIT_MIN));
                let field = div()
                    .w(field_w)
                    .h(field_h)
                    .flex()
                    .items_center()
                    .px(self.px(g::GAP))
                    .py(px(1.))
                    .text_size(self.view.typeface.body)
                    .text_color(ink.foreground)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, _: &MouseDownEvent, window, cx| {
                            window.focus(&view.focus, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(Field::mount(
                        cx.entity(),
                        self.view,
                        &self.view.typeface,
                        true,
                        window,
                        Some(&default_name),
                    ));
                let field = crate::controls::text_field(field, colors, self.corner(), focused)
                    .when(error.is_some(), |field| {
                        field.bg(if focused {
                            colors.field_error_focus
                        } else {
                            colors.field_error
                        })
                    });
                self.view.probe.attach(field, format!("{}:editor", row.id))
            } else {
                let shown = if customized {
                    custom_name.clone()
                } else {
                    default_name.clone()
                };
                let value = div()
                    .max_w(field_w)
                    .px(self.px(8.))
                    .py(px(2.))
                    .rounded(px(crate::controls::control_radius(
                        self.corner(),
                        crate::controls::Radius::Small,
                    )))
                    .border_1()
                    .border_color(if customized {
                        ink.hair
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if customized {
                        colors.field
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(self.view.typeface.body)
                    .text_color(if customized { colors.fg } else { ink.muted })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_right()
                    .child(SharedString::from(shown));
                match line.index {
                    Some(_) => self.view.probe.attach(value, format!("{}:value", row.id)),
                    None => value,
                }
            };

        let reset_slot: Div = if customized {
            let label = format!(
                "{} ({default_name})",
                self.view.panel.catalog.tr("places.tag.reset_name")
            );
            let plate = self
                .plate(
                    "settings-tag-reset",
                    Some(slot),
                    "undo",
                    (colors.hover_fill, colors.hover_ink),
                )
                .relative();
            let button = crate::accessibility::button(plate, label, None, true)
                .when(!self.view.choice_menu.opened(), |button| {
                    crate::controls::tooltip(
                        button,
                        self.view.panel.catalog.tr("places.tag.reset_name"),
                    )
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.panel.reset_tag_name(slot);
                    view.flush(cx);
                    cx.stop_propagation();
                }));
            self.row_control(line.index, &row.id, "reset", button)
        } else {
            div().size(px(self.s().action_slot())).flex_none()
        };

        let main_row = div()
            .h(px(self.s().control_row(Kind::Choice)))
            .w_full()
            .flex()
            .items_center()
            .gap(self.px(GAP))
            .px(self.px(PAD_X))
            .child(
                div()
                    .w(self.px(MARK_SLOT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(self.px(tags::SWATCH_SIZE))
                            .rounded_full()
                            .flex_none()
                            .bg(dot_ink),
                    ),
            )
            .child(self.label(line, ink.foreground, false))
            .child(editor_or_value)
            .child(reset_slot);

        let error_line = error.map(|msg| {
            let error_ink = if line.lifted {
                crate::palette::on_ground(
                    ink.error,
                    crate::palette::color(ink.foreground.opacity(crate::controls::ROW_FOCUS))
                        .over(crate::palette::color(ink.surface))
                        .quantized(),
                    4.6,
                )
            } else {
                ink.error
            };
            let notice = div()
                .w_full()
                .h(px(self.s().of(g::HINT_LINE) + self.s().of(4.)))
                .flex()
                .items_center()
                .justify_end()
                .pl(px(self.s().label_x()))
                .pr(px(self.s().of(PAD_X)
                    + self.s().action_slot()
                    + self.s().of(GAP)))
                .pb(self.px(4.))
                .text_size(self.view.typeface.caption)
                .line_height(px(self.s().of(g::HINT_LINE)))
                .text_color(error_ink)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(msg));
            self.view.probe.attach(notice, format!("{}:error", row.id))
        });

        base.flex().flex_col().child(main_row).children(error_line)
    }
}
