mod heading;
#[cfg(test)]
pub(super) use heading::heading_text;
pub(in crate::g2::settings_pages) use heading::GroupHeadingLayout;

use super::{
    geometry::{self as g, PAD_X},
    marks::inherited_mark,
    seams::{Ink, Request},
    view::SettingsView,
};
use flea::ui_logic_settings_pages::rows::{Kind, Row};
use gpui::{
    div, prelude::*, px, Context, Div, Font, FontWeight, MouseButton, Pixels, SharedString,
    TextRun, Window,
};

impl SettingsView {
    pub(in crate::g2::settings_pages) fn shown_row(
        &self,
        generation: u64,
        index: usize,
        hit: Option<usize>,
    ) -> Option<&Row> {
        if self.editor.retired
            || self.panel.generation != generation
            || self.panel.searching() != hit.is_some()
        {
            return None;
        }
        if let Some(hit) = hit {
            self.panel
                .target_at(hit)
                .and_then(|(section, at)| self.panel.everything_rows(section).get(at))
        } else {
            self.panel.rows.get(index)
        }
    }

    pub(super) fn dialog(&self) -> gpui::Stateful<Div> {
        div()
            .id("settings-card")
            .role(gpui::Role::Dialog)
            .aria_label(self.panel.catalog.tr("settings.title"))
    }

    /// The head: the pane's own mark in the title's ink, the pane's name, search toggle, esc and the close mark.
    pub(super) fn head(
        &self,
        ink: &Ink,
        card_w: f32,
        dimmed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.panel.scale;
        let size = px(s.even(24.).max(crate::controls::HIT_MIN));
        let glyph = s.even(16.);
        let colors = ink.controls;
        let button = |base: gpui::Stateful<Div>, mark_ink| {
            let base = base
                .relative()
                .size(size)
                .flex_none()
                .flex()
                .items_center()
                .justify_center();
            crate::controls::button_plate(
                base,
                self.panel.facts.corner,
                mark_ink,
                (colors.hover_fill, colors.hover_ink),
            )
        };
        let title_text = self
            .plugins
            .as_ref()
            .filter(|_| self.panel.section == "plugins" && !self.panel.searching())
            .map_or_else(
                || self.panel.title(),
                |plugin| plugin.read(cx).page().title(),
            );
        let esc_text = self.panel.catalog.tr("card.esc");
        let marks = self.head_marks(ink, size, glyph, dimmed, cx);
        let marks_w = if marks.len() > 1 {
            f32::from(size) + s.of(g::GAP) + glyph
        } else {
            glyph
        };
        let bold = Font {
            weight: FontWeight::BOLD,
            ..self.typeface.font.clone()
        };
        let title_w = shaped_in(&bold, title_text.clone(), self.typeface.caption, window);
        let esc_w = self.shaped(esc_text.clone(), self.typeface.caption, window);
        let fixed_with_esc = 2. * g::BORDER
            + 2. * s.of(PAD_X)
            + marks_w
            + 2. * f32::from(size)
            + 4. * s.of(g::GAP)
            + esc_w
            + g::LAYOUT_SLACK;
        let show_esc = !esc_text.is_empty() && fixed_with_esc + title_w <= card_w;
        div()
            .h(px(s.head))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(s.of(g::GAP)))
            .px(px(s.of(PAD_X)))
            .border_b_1()
            .border_color(ink.rule)
            .text_size(self.typeface.caption)
            .text_color(ink.foreground)
            .children(marks)
            .child(
                // The probe boxes the title text itself, so its centre is the drawn title's, not the head row's.
                div().flex_1().min_w_0().overflow_hidden().flex().child(
                    self.probe.attach(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .overflow_hidden()
                            .font_weight(FontWeight::BOLD)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(title_text)),
                        "title",
                    ),
                ),
            )
            .child({
                let searching = self.panel.query.is_some();
                let search_label = self.panel.catalog.tr("keys.action.search");
                button(
                    self.probe
                        .attach(div(), "search-toggle")
                        .id("settings-search")
                        .role(gpui::Role::Button)
                        .aria_label(search_label.clone())
                        .aria_selected(searching),
                    if searching {
                        ink.foreground
                    } else {
                        ink.muted_frame
                    },
                )
                .when(!dimmed, |control| {
                    crate::controls::tooltip(control, search_label)
                })
                .child(inherited_mark("search", glyph))
                .on_click(cx.listener(|view, _, window, cx| {
                    if !view.editor.retired {
                        if view.panel.query.is_some() {
                            view.panel.close_search();
                        } else {
                            view.panel.open_search();
                        }
                        window.focus(&view.focus, cx);
                        view.flush(cx);
                    }
                }))
            })
            .when(show_esc, |head| {
                head.child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(ink.muted)
                        .child(SharedString::from(esc_text)),
                )
            })
            .child({
                let close_label = self.panel.catalog.tr("card.close");
                button(
                    self.probe
                        .attach(div(), "close")
                        .id("settings-close")
                        .role(gpui::Role::Button)
                        .aria_label(close_label.clone()),
                    colors.control_ink,
                )
                .when(!dimmed, |control| {
                    crate::controls::tooltip(control, close_label)
                })
                .child(inherited_mark("x", glyph))
                .on_click(cx.listener(|view, _, _, cx| {
                    if !view.editor.retired {
                        view.panel.requests.push(Request::Close);
                        view.flush(cx);
                    }
                }))
            })
    }
}

impl SettingsView {
    /// The segment rule from the shaped widths: every option beside the label, or the chevron walk.
    pub(super) fn fits(&self, row: &Row, width: f32, window: &Window) -> bool {
        if row.labels.len() > crate::controls::INLINE_MAX
            || (!row.values.is_empty() && !row.values.contains(&row.selected))
        {
            return false;
        }
        let catalog = &self.panel.catalog;
        let scale = self.panel.scale;
        let options = row.labels.iter().map(|label| {
            if flea::ui_logic_settings_pages::visible::marks(row) {
                scale.even(g::VIEW_MARK)
            } else {
                self.segment_label_width(label.resolve(catalog), window)
            }
        });
        crate::controls::SegmentedTrack::width(scale.segments(), options, row.labels.len())
            + self.shaped(row.label.resolve(catalog), self.typeface.body, window)
            + scale.of(flea::ui_logic_settings_pages::visible::SEGMENT_CHROME)
            <= width
    }

    /// One line of `text` at `size` in the pane's face, as shaped widths decide every fit.
    pub(super) fn shaped(&self, text: String, size: Pixels, window: &Window) -> f32 {
        shaped_in(&self.typeface.font, text, size, window)
    }

    pub(super) fn segment_label_width(&self, label: String, window: &Window) -> f32 {
        crate::controls::SegmentedTrack::label_width(&label, &self.typeface, window)
    }

    /// Reserve the full line for stepped RTL choices so the value stacks before the label wraps.
    pub(super) fn room(&self, row: &Row, segment: bool, width: f32, window: &Window) -> g::Room {
        #[cfg(test)]
        if row.kind == Kind::HiddenDevice {
            let (rooms, shapes) = self.hidden_counters.get();
            self.hidden_counters.set((rooms + 1, shapes));
        }
        let catalog = &self.panel.catalog;
        let label = row.label.resolve(catalog);
        let word = if row.kind == Kind::Choice
            && !segment
            && crate::locale_geometry::Direction::from_locale(catalog.locale()).is_rtl()
        {
            self.shaped(label, self.typeface.body, window)
        } else {
            self.label_width(&label, window)
        };
        g::control_room(
            row,
            segment,
            width,
            self.panel.scale,
            word,
            |text| self.shaped(text.resolve(catalog), self.typeface.body, window),
            |text| {
                let label = text.resolve(catalog);
                if segment && row.labels.contains(text) {
                    self.segment_label_width(label, window)
                } else {
                    self.shaped(label, self.typeface.caption, window)
                }
            },
        )
    }

    /// The label's longest unbroken piece in the lifted search weight, rounded up to a layout pixel.
    pub(super) fn longest_word(&self, label: &str, window: &Window) -> f32 {
        let bold = Font {
            weight: FontWeight::BOLD,
            ..self.typeface.font.clone()
        };
        let pieces = super::wrap::unbroken(label);
        let base = pieces
            .iter()
            .map(|word| shaped_in(&bold, (*word).to_owned(), self.typeface.body, window))
            .fold(0., f32::max)
            .ceil();
        super::wrap::min_unbroken_width(label, &pieces, bold, self.typeface.body, base, window)
    }
}

impl SettingsView {
    pub(super) fn hint_units(&self, row: &Row, width: f32, window: &Window) -> Vec<String> {
        let text = row.label.resolve(&self.panel.catalog);
        let rtl = self.panel.catalog.locale().right_to_left;
        let room = self.hint_room(row, width);
        super::hint_bidi::hint_units_in(&text, rtl, room, |unit| self.unit_width(unit, window))
    }

    /// The width a wrapping hint's units pack into: the pane less the hint's own inset.
    pub(super) fn hint_room(&self, row: &Row, width: f32) -> f32 {
        let s = self.panel.scale;
        let inset = if row.footer {
            2. * s.of(PAD_X)
        } else {
            s.label_x() + s.of(PAD_X)
        };
        (width - inset).max(0.)
    }

    pub(super) fn unit_width(&self, unit: &str, window: &Window) -> f32 {
        shaped_in(
            &self.typeface.font,
            unit.to_owned(),
            self.typeface.caption,
            window,
        )
    }

    /// Plugin dialogs center over the Settings window and retain the plugin keyboard owner.
    pub(super) fn plugin_card(&self, window: &Window, cx: &gpui::App) -> Option<Div> {
        self.plugins
            .as_ref()
            .filter(|_| self.panel.section == "plugins" && !self.panel.searching())
            .and_then(|plugin| plugin.read(cx).card(plugin.clone(), window))
            .map(|card| {
                div()
                    .absolute()
                    .size_full()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .child(card)
            })
    }
}

/// One line of `text` at `size` in `font`.
pub(super) fn shaped_in(font: &Font, text: String, size: Pixels, window: &Window) -> f32 {
    let text = SharedString::from(text);
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text, size, &[run], None)
            .width,
    )
}
