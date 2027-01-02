//! Conditional Hidden Drives rows inside Settings > Places with sibling-aware fitting and two-line reflow.
use super::*;
use flea::ui_logic_settings_pages::rows::focusable;
use gpui::{MouseButton, MouseDownEvent};

#[path = "hidden_device_fit.rs"]
mod fit;
#[path = "hidden_device_layout.rs"]
mod layout;

pub(in crate::g2::settings_pages) use layout::{HiddenDeviceLayout, PrecomputedHiddenLayouts};

impl Rows<'_> {
    pub(in crate::g2::settings_pages) fn accessible_row_label(
        &self,
        line: &Line<'_>,
        steps: bool,
    ) -> String {
        let row = line.row;
        if steps || row.kind == Kind::TagName {
            let value = row.value.resolve(&self.view.panel.catalog);
            if value.is_empty() {
                self.text(row)
            } else {
                format!("{} ({value})", self.text(row))
            }
        } else if row.kind == Kind::Group && line.section.is_none() && !row.action.is_empty() {
            let action = row.value.resolve(&self.view.panel.catalog);
            if action.is_empty() {
                self.text(row)
            } else {
                action
            }
        } else if row.kind == Kind::HiddenDevice {
            if let Some(layout) = line.hidden.as_ref()
                && !layout.accessible_drive.is_empty()
            {
                return layout.accessible_drive.clone();
            }
            if !row.caption.is_empty() {
                format!(
                    "{}, {}",
                    self.text(row),
                    row.caption.resolve(&self.view.panel.catalog)
                )
            } else {
                self.text(row)
            }
        } else {
            self.text(row)
        }
    }

    pub(super) fn hidden_device(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let (row, ink, catalog) = (line.row, self.ink, &self.view.panel.catalog);
        let colors = ink.controls;
        let label_ink = if line.lifted {
            colors.bright
        } else {
            ink.foreground
        };
        let drive_name = self.text(row);
        let disambiguator = row.caption.resolve(catalog);
        let action_text = row.value.resolve(catalog);
        let index = line.index.or(line.hit);
        let hit = line.hit;
        let generation = self.view.panel.generation;
        let enabled = index.is_some() && focusable(row) && !row.inert;
        let active = line.lifted
            && line.index.is_some()
            && self.view.panel.query.is_none()
            && !self.view.panel.editing_tag();

        let s = self.s();
        let pill_h = s.segment_pill().max(crate::controls::HIT_MIN);
        let pad_x = s.of(crate::controls::BUTTON_PAD);
        let button_id = ("settings-show-device", index.unwrap_or(0));
        let show_key = format!("{}:show", row.id);
        let button = crate::controls::secondary_plate_on_row(
            div()
                .id(button_id)
                .h(px(pill_h))
                .min_w(px(crate::controls::HIT_MIN))
                .px(px(pad_x))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_size(self.view.typeface.caption)
                .whitespace_nowrap()
                .child(SharedString::from(action_text.clone())),
            colors,
            self.corner(),
            active,
            line.lifted && !active,
        );
        let layout = line.hidden.as_ref();
        let accessible = layout
            .map(|l| l.accessible_button.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if disambiguator.is_empty() {
                    format!("{action_text} ({drive_name})")
                } else {
                    format!("{action_text} ({drive_name}, {disambiguator})")
                }
            });
        let two_line = layout.is_some_and(|l| l.two_line);
        let action_on_line2 = layout.is_some_and(|l| l.action_on_line2);
        let caption_on_line1 =
            layout.is_some_and(|l| l.caption_place == layout::CaptionPlace::Line1);
        let line2_indent =
            layout.is_some_and(|l| l.caption_place == layout::CaptionPlace::Line2Indented);
        let fitted_caption = layout.map(|l| l.fitted_caption.clone()).unwrap_or_else(|| {
            if disambiguator.is_empty() {
                String::new()
            } else {
                format!("({disambiguator})")
            }
        });
        let has_caption = !fitted_caption.is_empty();
        let show_key_click = show_key.clone();
        let label_key_click = format!("{}:label", row.id);
        let disambig_key_click = format!("{}:disambig", row.id);
        let button = crate::accessibility::button(button, accessible, None, enabled)
            .when(active, |button| button.aria_active_descendant())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(index.filter(|_| enabled), |button, index| {
                button.on_click(cx.listener(move |view, event, window, cx| {
                    cx.stop_propagation();
                    let Some(row) = view
                        .shown_row(generation, index, hit)
                        .filter(|row| row.kind == Kind::HiddenDevice && focusable(row))
                    else {
                        return;
                    };
                    if matches!(event, gpui::ClickEvent::Mouse(_)) {
                        if !view.probe.has_pointer_room(&show_key_click) {
                            return;
                        }
                        let clipped_context = (action_on_line2
                            && !view.probe.is_fully_visible(&label_key_click))
                            || (has_caption && !view.probe.is_fully_visible(&disambig_key_click));
                        if two_line && clipped_context {
                            view.panel.reveal_shown(index, hit);
                            if hit.is_none() {
                                window.focus(&view.focus, cx);
                            }
                            view.flush(cx);
                            return;
                        }
                    }
                    let _ = row;
                    view.panel.press_shown(index, hit, Press::Row);
                    if hit.is_none() {
                        window.focus(&view.focus, cx);
                    }
                    view.flush(cx);
                }))
            });
        let button_wrap = self
            .view
            .probe
            .attach(div().relative().flex_none().child(button), show_key);

        let base = if let Some(row_index) = line.index.filter(|_| enabled) {
            let row_id = row.id.clone();
            base.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _: &MouseDownEvent, window, cx| {
                    if !view.probe.row_has_pointer_room(&row_id) {
                        return;
                    }
                    if view.shown_row(generation, row_index, None).is_none() {
                        return;
                    }
                    view.panel.commit_other_tag_edit(row_index);
                    if let Some(next_index) = view.panel.rows.iter().position(|r| {
                        r.id == row_id && r.kind == Kind::HiddenDevice && focusable(r)
                    }) {
                        view.panel.focus_pane_row(next_index);
                        view.panel.reveal();
                        window.focus(&view.focus, cx);
                        view.flush(cx);
                    }
                }),
            )
        } else {
            base
        };

        let shown_label = layout.map_or(drive_name.as_str(), |l| l.display_label.as_str());
        let label_runs = line
            .run
            .map(|run| match layout {
                Some(l) => fit::map_elided_runs(
                    drive_name.chars().count(),
                    (run.start, run.length),
                    &l.label_spans,
                ),
                None => vec![(run.start, run.length)],
            })
            .unwrap_or_default();

        let label_floor = f32::from(self.view.typeface.body) * g::LABEL_FLOOR;
        let label_min_w = layout.map_or(label_floor, |l| l.label_min_w.min(label_floor));
        let label_box = |grow: bool, zero_min: bool| {
            let id = row.id.clone();
            let min_w = if zero_min { 0. } else { label_min_w };
            let box_div = div().relative().min_w(px(min_w)).overflow_hidden().child(
                super::super::marks::washed_multi(
                    shown_label,
                    &label_runs,
                    line.lifted,
                    self.ink.wash14,
                )
                .debug_selector(move || format!("settings-label-{id}"))
                .overflow_hidden()
                .text_color(label_ink)
                .whitespace_nowrap()
                .text_ellipsis(),
            );
            let box_div = if grow {
                box_div.flex_1()
            } else {
                box_div.flex_initial()
            };
            self.view.probe.attach(box_div, format!("{}:label", row.id))
        };

        let disambig_box = |cell: Div| {
            self.view.probe.attach(
                cell.relative()
                    .whitespace_nowrap()
                    .text_size(self.view.typeface.caption)
                    .text_color(ink.muted)
                    .child(SharedString::from(fitted_caption.clone())),
                format!("{}:disambig", row.id),
            )
        };

        if action_on_line2 || (two_line && has_caption) {
            let row1 = div()
                .w_full()
                .flex()
                .items_center()
                .gap(self.px(GAP))
                .child(self.slot(row));
            let (row1, row2) = if action_on_line2 {
                let wrap_h = px(s.line(g::WRAP_LINE));
                let row1 = if has_caption && caption_on_line1 {
                    row1.child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .gap(px(s.of(6.)))
                            .overflow_hidden()
                            .child(label_box(false, true).line_height(wrap_h))
                            .child(disambig_box(div().flex_none().line_height(wrap_h))),
                    )
                } else {
                    row1.child(label_box(true, false).line_height(wrap_h))
                };
                let line2_caption = has_caption && !caption_on_line1;
                let mut row2 = div().w_full().flex().items_center().gap(px(s.of(6.)));
                if line2_caption && line2_indent {
                    row2 = row2.pl(px(s.of(MARK_SLOT) + s.of(GAP)));
                }
                let row2 = if line2_caption {
                    row2.child(disambig_box(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .line_height(wrap_h),
                    ))
                } else {
                    row2.child(div().flex_1())
                }
                .child(button_wrap);
                (row1, row2)
            } else {
                let row1 = row1.child(label_box(true, false)).child(button_wrap);
                let row2 = div()
                    .w_full()
                    .pl(px(s.of(MARK_SLOT) + s.of(GAP)))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .child(disambig_box(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .line_height(px(s.line(g::WRAP_LINE))),
                    ));
                (row1, row2)
            };
            return base
                .flex()
                .flex_col()
                .justify_center()
                .px(self.px(PAD_X))
                .child(row1)
                .child(row2);
        }

        let name_cell = if !has_caption {
            label_box(true, false)
        } else {
            let inner_gap = s.of(6.);
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .gap(px(inner_gap))
                .overflow_hidden()
                .child(label_box(false, false))
                .child(disambig_box(div().flex_none()))
        };

        base.flex()
            .items_center()
            .gap(self.px(GAP))
            .px(self.px(PAD_X))
            .child(self.slot(row))
            .child(name_cell)
            .child(button_wrap)
    }
}
