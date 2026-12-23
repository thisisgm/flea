//! Settings row controls, including the segmented and stepped choice presentations.
use super::*;
use flea::ui_logic_settings_pages::{pages::column_grip, rows::focusable, visible::marks, Text};

impl Rows<'_> {
    pub(super) fn hero(&self, base: gpui::Stateful<Div>, row: &Row) -> gpui::Stateful<Div> {
        let catalog = &self.view.panel.catalog;
        base.pt(self.px(14.))
            .flex()
            .flex_col()
            .items_center()
            .gap(self.px(GAP))
            .text_color(self.ink.foreground)
            .child(mark("flea", self.s().of(38.), self.ink.accent))
            .child(
                div()
                    .line_height(self.px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(SharedString::from(row.label.resolve(catalog))),
            )
            .child(
                div()
                    .line_height(self.px(16.))
                    .text_size(self.view.typeface.caption)
                    .child(SharedString::from(row.value.resolve(catalog))),
            )
    }

    /// The same icon slot is used for each control, including search results.
    fn slot(&self, row: &Row) -> Div {
        let urgent = row.role == Role::Error;
        let ink = if urgent {
            self.ink.error
        } else if row.glyph == "maximize" {
            self.ink.row_icon(self.ink.muted_frame, 4.5)
        } else {
            self.ink.muted_frame
        };
        let s = self.s();
        let drawn = match (row.mark, super::super::option_icons::name(row)) {
            ("", "") => None,
            ("", "arrow-left")
                if crate::locale_geometry::Direction::from_locale(
                    self.view.panel.catalog.locale(),
                )
                .is_rtl() =>
            {
                Some(mark("arrow-right", s.of(g::ROW_MARK), ink))
            }
            ("", glyph) => Some(mark(glyph, s.of(g::ROW_MARK), ink)),
            ("flea", _) => Some(mark("flea", s.of(g::ROW_MARK), ink)),
            (brand, _) => Some(mark(brand, s.of(g::BRAND_MARK), ink)),
        };
        div()
            .w(self.px(MARK_SLOT))
            .h(self.px(g::ROW_MARK))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(drawn)
    }

    /// A label and its control: value, caption, segment or chevron, lock, box, in SettingsRow.qml's order.
    pub(super) fn control(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        wrapped: bool,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let catalog = &self.view.panel.catalog;
        let urgent = row.role == Role::Error;
        let label_ink = if urgent {
            ink.error
        } else if matches!(row.kind, Kind::Lock | Kind::Fact) {
            ink.muted
        } else {
            if line.lifted {
                ink.controls.bright
            } else {
                ink.foreground
            }
        };
        let segment = row.kind == Kind::Choice && line.segment && row.labels.len() > 1;
        let steps = row.kind == Kind::Choice && !segment;
        let width = self.view.panel.pane.0;
        let shows_value = matches!(row.kind, Kind::Fact | Kind::Action) && !row.value.is_empty()
            || steps
            || (row.kind == Kind::Check && !row.value.is_empty());
        let action_chevron = row.kind == Kind::Action && !row.inert;
        let value_ink = if row.role == Role::Accent {
            ink.accent
        } else if steps
            || row.role == Role::Live
            || (line.lifted && matches!(row.value, Text::List(_)))
        {
            ink.foreground
        } else {
            ink.muted
        };
        let index = line.index.or(line.hit);
        let room = line.room.unwrap_or(g::Room {
            label: 0.,
            value: width * g::VALUE_SHARE,
            caption: (width * g::CAPTION_SHARE).round(),
        });
        let value = if line.summary.is_empty() {
            div()
                .max_w(px(room.value))
                .whitespace_nowrap()
                .text_color(value_ink)
                .map(|value| {
                    if row.elide_head {
                        value.text_ellipsis_start()
                    } else {
                        value.text_ellipsis()
                    }
                })
                .child(SharedString::from(row.value.resolve(catalog)))
        } else {
            div()
                .debug_selector(|| "settings-summary".to_owned())
                .w(px(room.value.floor()))
                .flex_none()
                .flex()
                .flex_col()
                .text_right()
                .whitespace_normal()
                .line_height(px(self.s().line(g::WRAP_LINE)))
                .text_color(value_ink)
                .children(
                    line.summary
                        .iter()
                        .map(|text| div().child(SharedString::from(text.clone()))),
                )
        };
        base.flex()
            .items_center()
            .gap(self.px(GAP))
            .px(self.px(PAD_X))
            .child(self.slot(row))
            .child(self.label(line, label_ink, wrapped))
            .when(shows_value, |line| line.child(value))
            .when(!row.caption.is_empty(), |line| {
                line.child(
                    div()
                        .max_w(px(room.caption))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(self.view.typeface.caption)
                        .text_color(ink.muted)
                        .child(SharedString::from(row.caption.resolve(catalog))),
                )
            })
            .when(segment, |base| base.child(self.segment(line, cx)))
            .when(steps || action_chevron, |base| {
                base.child(
                    self.view
                        .probe
                        .attach(div(), format!("step:{}", row.id))
                        .id(("settings-chevron", index.unwrap_or(0)))
                        .children(crate::g2::plugin_settings::mark::Mark::trailing_chevron(
                            crate::locale_geometry::trailing_chevron(
                                crate::locale_geometry::Direction::from_locale(catalog.locale())
                                    .is_rtl(),
                            ),
                            self.s().of(MARK_SLOT),
                            ink.muted_frame,
                        ))
                        .when(steps, |chevron| {
                            let label =
                                format!("{} ({})", self.text(row), row.value.resolve(catalog));
                            self.control_target(chevron, line, Press::Step, label, None, cx)
                        }),
                )
            })
            .when(row.kind == Kind::Lock, |line| {
                line.child(mark("lock", self.s().of(MARK_SLOT), ink.muted_frame))
            })
            .when(column_grip(row), |base| base.child(self.grip(line, cx)))
            .when_some(line.checkbox_state(), |line, state| {
                line.child(super::super::marks::check_enabled(
                    state,
                    ink,
                    self.corner(),
                    self.s(),
                    row.available && !row.inert,
                ))
            })
    }

    /// Selection stays inside the existing choice bounds.
    fn segment(&self, line: &Line<'_>, cx: &mut Context<SettingsView>) -> Div {
        let row = line.row;
        let ink = self.ink;
        let catalog = &self.view.panel.catalog;
        let glyphs = marks(row);
        let track = crate::controls::SegmentedTrack {
            colors: ink.controls,
            corner: self.corner(),
            metrics: self.s().segments(),
        };
        let cells = row.labels.iter().enumerate().map(|(stop, label)| {
            let current = *label == row.value;
            let name = label.resolve(catalog);
            let cell = self
                .view
                .probe
                .attach(div(), format!("choice:{}:{stop}", row.id))
                .id(("settings-cell", stop))
                .relative()
                .text_size(self.view.typeface.caption);
            let label = if glyphs {
                let glyph = row.values.get(stop).map_or("file", |v| view_mark(v));
                // At 16px the thin list strokes straddle pixel boundaries on the raised plate.
                let glyph = if current && glyph == "list" {
                    "list-bold"
                } else {
                    glyph
                };
                super::super::marks::inherited_mark(glyph, self.s().even(g::VIEW_MARK))
                    .into_any_element()
            } else {
                crate::controls::SegmentedTrack::label(name.clone().into(), current)
                    .into_any_element()
            };
            let cell = track.option(
                cell,
                label,
                current,
                row.available && !row.inert,
                crate::list::hover_wash::HoverWash::on(cx),
            );
            let accessible = format!("{}: {name}", self.text(row));
            self.control_target(cell, line, Press::Pick(stop), accessible, Some(current), cx)
        });
        track.well().children(cells)
    }

    pub(in crate::g2::settings_pages) fn control_target(
        &self,
        control: gpui::Stateful<Div>,
        line: &Line<'_>,
        press: Press,
        label: String,
        selected: Option<bool>,
        cx: &Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let index = line
            .index
            .or(line.hit)
            .filter(|_| focusable(line.row) && !line.row.inert);
        let hit = line.hit;
        let control = match line.toggled() {
            Some(value) => crate::accessibility::checkbox(control, label, value, index.is_some()),
            None => crate::accessibility::button(control, label, selected, index.is_some()),
        };
        let focused = line.lifted && selected != Some(false) && self.view.panel.query.is_none();
        let pointer_key = match press {
            Press::Pick(stop) => format!("choice:{}:{stop}", line.row.id),
            _ => format!("row:{}", line.row.id),
        };
        let generation = self.view.panel.generation;
        control.when_some(index, |control, index| {
            let control = control.when(focused, |control| control.aria_active_descendant());
            control.on_click(cx.listener(move |view, event, window, cx| {
                cx.stop_propagation();
                let Some(row) = view
                    .shown_row(generation, index, hit)
                    .filter(|row| focusable(row) && !row.inert)
                else {
                    return;
                };
                if matches!(event, gpui::ClickEvent::Mouse(_))
                    && !view.probe.has_pointer_room(&pointer_key)
                {
                    return;
                }
                if let Press::Pick(stop) = press
                    && row.labels.get(stop).is_none_or(|label| *label == row.value)
                {
                    return;
                }
                if press == Press::Step && view.open_choice(generation, index, hit, window, cx) {
                    window.focus(&view.focus, cx);
                    return;
                }
                view.panel.press_shown(index, hit, press);
                view.flush(cx);
            }))
        })
    }

    pub(super) fn remove_button(
        &self,
        control: gpui::Stateful<Div>,
        line: &Line<'_>,
        cx: &Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let label = format!(
            "{} ({})",
            self.view.panel.catalog.tr("places.favorite.remove"),
            self.text(row)
        );
        let index = line.index.filter(|_| focusable(row));
        let generation = self.view.panel.generation;
        crate::accessibility::button(control, label, None, index.is_some()).when_some(
            index,
            |button, index| {
                button.on_click(cx.listener(move |view, event, _, cx| {
                    cx.stop_propagation();
                    if view.shown_row(generation, index, None).is_some_and(|row| {
                        row.kind == Kind::Favourite
                            && (!matches!(event, gpui::ClickEvent::Mouse(_))
                                || view.probe.row_has_pointer_room(&row.id))
                    }) {
                        view.panel.press(index, Press::Remove);
                        view.flush(cx);
                    }
                }))
            },
        )
    }
}

/// The view a Last-used view value names, as its mark.
fn view_mark(value: &str) -> &'static str {
    match value {
        "columns" => "columns",
        "grid" => "grid",
        "dual" => "dual",
        _ => "list",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::g2::settings_pages::geometry_tests::settings_in;
    use gpui::{
        accesskit::{Action, Node},
        Element, TestAppContext,
    };

    #[gpui::test]
    fn settings_choice_accessibility_follows_localized_value_and_search(cx: &mut TestAppContext) {
        let settings = cx.new(|cx| SettingsView::new(settings_in("de"), cx));
        settings.update(cx, |view, cx| {
            let ink = Ink::default();
            let index = view.panel.cursor;
            for selected in [1, 2] {
                if selected == 2 {
                    view.panel.press(index, Press::Pick(2));
                }
                let row = &view.panel.rows[index];
                assert_eq!(row.id, "rememberPerFolder");
                let line = Line::row(row, index, true);
                let rows = Rows {
                    view,
                    ink: &ink,
                    heights: &[],
                };
                for (stop, option) in row.labels.iter().enumerate() {
                    let label = option.resolve(&view.panel.catalog);
                    let cell = rows.control_target(
                        div().id(("settings-cell", stop)),
                        &line,
                        Press::Pick(stop),
                        label.clone(),
                        Some(*option == row.value),
                        cx,
                    );
                    let mut node = Node::new(cell.a11y_role().unwrap());
                    cell.write_a11y_info(&mut node);
                    assert_eq!(node.role(), gpui::Role::Button);
                    assert_eq!(node.label(), Some(label.as_str()));
                    assert_eq!(node.is_selected(), Some(selected == stop));
                    assert!(node.supports_action(Action::Click));
                }
            }
            view.panel.query_changed("a".into());
            let clear = view.search_clear(cx);
            let mut node = Node::new(clear.a11y_role().unwrap());
            clear.write_a11y_info(&mut node);
            assert_eq!(node.role(), gpui::Role::Button);
            assert!(node
                .label()
                .is_some_and(|name| !name.is_empty() && name != "Remove Filter"));
            assert!(node.supports_action(Action::Click));
            view.panel.query_changed(String::new());
            assert!(view.search_clear(cx).a11y_role().is_none());
        });
    }
}
