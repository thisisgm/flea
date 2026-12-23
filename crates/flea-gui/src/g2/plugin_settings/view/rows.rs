use super::*;

impl PluginsPane {
    pub(super) fn row(
        &self,
        index: usize,
        row: &Row,
        cursor: bool,
        cx: &mut Context<Self>,
    ) -> AnyRow {
        let t = self.tokens;
        let note = |text: &str, pad: &[f32], leading| {
            let mut d = div()
                .text_size(self.input_typeface.caption)
                .line_height(gpui::relative(leading))
                .text_color(t.muted)
                .pt(self.px(pad[0]))
                .pr(self.px(pad[1]))
                .pb(self.px(pad[2]));
            // A hint starts at the label column: after the mark column on a gutter page, at the rail otherwise.
            let left = pad.get(3).filter(|_| self.page.gutter()).unwrap_or(&pad[1]);
            d = d.pl(self.px(*left));
            self.probe
                .attach(d, format!("note:{index}"))
                .id(("st2-row", index))
                .child(SharedString::from(text.to_string()))
        };
        match row {
            Row::Group {
                label,
                switch,
                action,
                ..
            } => self.heading(label, *switch, action.as_deref(), index, cursor, cx),
            Row::Rule => div()
                .id(("st2-row", index))
                .mt(self.px(m::RULE_ABOVE))
                .h(self.px(m::RULE_BELOW))
                .border_t_1()
                .border_color(t.rule()),
            Row::Description { text } => note(text, &m::DESCRIPTION, 1.5),
            Row::Failure { text } => note(text, &m::DESCRIPTION, 1.5).text_color(t.error),
            Row::Hint { text } => note(text, &m::HINT, 1.3).mt(-self.px(m::HINT_TUCK)),
            Row::Plugin {
                name,
                glyph,
                mark,
                on,
                failure,
                ..
            } => {
                // The row opens the plugin. Only its switch toggles it.
                let target = div()
                    .id(("st2-switch-target", index))
                    .h_full()
                    .min_w(px(crate::controls::HIT_MIN))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(self.switch(*on, index));
                let switch = toggle_target(target, name, *on, true, cursor)
                    .role(gpui::Role::Switch)
                    .on_click(cx.listener(move |pane, _, _, cx| {
                        cx.stop_propagation();
                        pane.page.toggle(index, pane.wire.as_ref());
                        cx.notify();
                    }));
                let line = crate::accessibility::button(
                    self.line(index),
                    name.clone(),
                    Some(cursor),
                    true,
                )
                .children(self.plugin_slot(glyph, mark))
                .child(self.label(name, t.fg))
                .children(failure.as_deref().map(|word| row_value(word, t.error)))
                .child(switch)
                .children(self.chevron());
                self.interactive(line, index, cursor, true, cx)
            }
            Row::Check {
                label,
                glyph,
                on,
                available,
                ..
            } => {
                let line = self
                    .control_line(index)
                    .children(self.slot(glyph, m::ROW_GLYPH))
                    .child(self.label(
                        label,
                        if *available {
                            t.fg
                        } else {
                            t.controls.disabled_ink
                        },
                    ))
                    .child(self.checkbox(*on, index));
                let line = toggle_target(line, label, *on, *available, cursor);
                self.interactive(line, index, cursor, *available, cx)
            }
            Row::Choice { .. } => self.choice_row(index, row, cursor, cx),
            Row::Number {
                label,
                value,
                min,
                max,
                unit,
                available,
                ..
            } => {
                let count = self.page.catalog().locale().format_count(*value);
                let shown = if unit.is_empty() {
                    count
                } else {
                    self.page
                        .catalog()
                        .tr_args("plugins.value.unit", &[&count, unit])
                };
                let line = self
                    .line(index)
                    .children(self.slot("", m::ROW_GLYPH))
                    .child(self.label(
                        label,
                        if *available {
                            t.fg
                        } else {
                            t.controls.disabled_ink
                        },
                    ))
                    .child(self.step_button(index, label, false, *available && value > min, cx))
                    .child(row_value(
                        &shown,
                        if *available {
                            t.fg
                        } else {
                            t.controls.disabled_ink
                        },
                    ))
                    .child(self.step_button(index, label, true, *available && value < max, cx));
                self.interactive(line, index, cursor, *available, cx)
            }
            Row::Field {
                label,
                glyph,
                value,
                available,
                ..
            } => {
                // An empty field reads None at rest; its placeholder shows only in the Edit card.
                let (shown, ink) = if value.is_empty() {
                    (self.page.catalog().tr("plugins.value.none"), t.muted)
                } else {
                    (value.clone(), t.fg)
                };
                let line = crate::accessibility::button(
                    self.line(index),
                    format!("{label}: {shown}"),
                    None,
                    *available,
                )
                .children(self.slot(glyph, m::ROW_GLYPH))
                .child(self.label(
                    label,
                    if *available {
                        t.fg
                    } else {
                        t.controls.disabled_ink
                    },
                ))
                .child(self.probe.attach(
                    row_value(
                        &shown,
                        if *available {
                            ink
                        } else {
                            t.controls.disabled_ink
                        },
                    ),
                    format!("value:{index}"),
                ));
                self.interactive(line, index, cursor, *available, cx)
            }
            Row::Fact { text, value } => self
                .line(index)
                .children(self.slot("", m::ROW_GLYPH))
                .child(
                    self.label(text, t.muted)
                        .when(!value.is_empty(), |label| label.flex_none().flex_shrink(1.)),
                )
                .when(!value.is_empty(), |line| {
                    line.child(
                        row_value(value, t.muted)
                            .flex_1()
                            .min_w_0()
                            .when(self.page.facts_right(), |value| value.text_right())
                            .text_ellipsis_middle(),
                    )
                }),
            Row::Action {
                id,
                label,
                glyph,
                value,
                chevron,
                available,
            } => {
                let ink = if id == UPDATE_ID { t.fg } else { t.muted };
                let a11y_label = if value.is_empty() {
                    label.clone()
                } else {
                    format!("{label}: {value}")
                };
                let line =
                    crate::accessibility::button(self.line(index), a11y_label, None, *available)
                        .children(self.slot(glyph, m::ROW_GLYPH))
                        .child(
                            self.label(
                                label,
                                if *available {
                                    t.fg
                                } else {
                                    t.controls.disabled_ink
                                },
                            )
                            .when(!value.is_empty(), |label| {
                                label.flex_none().max_w(gpui::relative(0.6))
                            }),
                        )
                        .when(!value.is_empty(), |line| {
                            let ink = if *available {
                                ink
                            } else {
                                t.controls.disabled_ink
                            };
                            let value = if id == flea::ui_logic_plugin_settings::flux::FOLDER_ID {
                                self.received_folder_value(value, ink)
                            } else {
                                row_value(value, ink).text_right().text_ellipsis_middle()
                            };
                            line.child(value.flex_1().min_w_0())
                        })
                        .when(*chevron, |line| line.children(self.action_chevron()));
                self.interactive(line, index, cursor, *available, cx)
            }
            Row::Favourite {
                label,
                glyph,
                error,
                available,
                ..
            } => {
                let line =
                    crate::accessibility::button(self.line(index), label.clone(), None, *available)
                        .children(self.slot(glyph, m::ROW_GLYPH))
                        .child(self.label(
                            label,
                            if *available {
                                t.fg
                            } else {
                                t.controls.disabled_ink
                            },
                        ))
                        .when(!error.is_empty(), |line| {
                            line.child(row_value(error, t.error))
                        });
                self.interactive(line, index, cursor, *available, cx)
            }
        }
    }
}
