//! Responsive fit and narrow-pane stacking measurements for plugin settings rows.
use super::PluginsPane;
use crate::controls::{even_px, SegmentedTrack};
use crate::g2::plugin_settings::dropdown::{look, Look};
use crate::g2::plugin_settings::mark::{chevron_bearing, metrics as m};
use crate::g2::settings_pages::wrap::{label::elide_wrapped_text, wrapped_line_count};
use crate::g2::status_feedback::caption::{heading_for, tracking_for};
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{FontWeight, Pixels, TextRun, Window};

/// Maximum share of inner row width a single-line action label may occupy before stacking.
pub(super) const ACTION_LABEL_SHARE: f32 = 0.6;
/// Line caps for stacked menu rows so selection and chevron remain inside the keyboard viewport.
pub(super) const MENU_LABEL_MAX_LINES: usize = 3;
pub(super) const MENU_VALUE_MAX_LINES: usize = 3;

impl PluginsPane {
    fn text_width(&self, text: &str, size: Pixels, bold: bool, window: &Window) -> f32 {
        let mut font = self.input_typeface.font.clone();
        if bold {
            font.weight = FontWeight::BOLD;
        }
        let run = TextRun {
            len: text.len(),
            font,
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .layout_line(text, size, &[run], None)
                .width,
        )
    }

    fn body_width(&self, text: &str, window: &Window) -> f32 {
        self.text_width(text, self.input_typeface.body, false, window)
    }

    fn tracked_width(&self, text: &str, language: &str, bold: bool, window: &Window) -> f32 {
        let size = self.input_typeface.caption;
        if tracking_for(language) == 0. {
            return self.text_width(text, size, bold, window);
        }
        let spacing = self.scale().line(m::TRACKING);
        let mut total = spacing;
        for ch in text.chars() {
            let mut buf = [0u8; 4];
            total += self.text_width(ch.encode_utf8(&mut buf), size, bold, window) + spacing;
        }
        total
    }

    pub(super) fn measure_choice_fit(&mut self, window: &Window) {
        let scale = self.scale();
        let metrics = scale.segments();
        let width = self
            .pane_width
            .unwrap_or_else(|| window.viewport_size().width.into());
        let gap = scale.of(m::GAP);
        let inner_w = (width - 2. * scale.of(m::PAD_X)).max(0.);
        let content_w = (inner_w - f32::from(self.indent())).max(0.);
        let chrome = 2. * scale.of(m::PAD_X) + gap + f32::from(self.indent());
        let label_floor =
            f32::from(self.input_typeface.body) * crate::g2::settings_pages::geometry::LABEL_FLOOR;
        let min_value = scale.of(m::MIN_VALUE);
        let label_cap = (inner_w * ACTION_LABEL_SHARE).floor();
        let language = self.page.catalog().language().to_owned();
        self.last_inner_w = inner_w;
        self.caption_space_w = self.text_width(" ", self.input_typeface.caption, false, window);
        self.heading_space_w = self.text_width(" ", self.input_typeface.caption, true, window);
        self.overflow_choices.clear();
        self.stacked_rows.clear();
        self.stacked_headings.clear();
        self.bounded_choice_text.clear();
        for (index, row) in self.page.rows().iter().enumerate() {
            match row {
                Row::Group {
                    label,
                    switch,
                    action,
                    ..
                } => {
                    let upper = heading_for(label, &language);
                    let heading_w = self.tracked_width(&upper, &language, true, window);
                    let overflows = if switch.is_some() {
                        let on_word = self.page.catalog().tr("plugins.switch.on");
                        let off_word = self.page.catalog().tr("plugins.switch.off");
                        let word_w = self
                            .tracked_width(&on_word, &language, false, window)
                            .max(self.tracked_width(&off_word, &language, false, window));
                        let switch_w = (even_px(scale.of(m::BOX)) * 1.6).round();
                        heading_w + gap + word_w + gap + switch_w > inner_w
                    } else if let Some(action) = action {
                        let text_w =
                            self.text_width(action, self.input_typeface.caption, false, window);
                        let btn_w = 2. * scale.of(6.)
                            + scale.of(m::ACTION_GLYPH)
                            + scale.of(m::ACTION_GAP)
                            + text_w;
                        heading_w + gap + btn_w > inner_w
                    } else {
                        heading_w > inner_w
                    };
                    if overflows {
                        self.stacked_headings.insert(index);
                    }
                }
                Row::Choice {
                    label,
                    labels,
                    values,
                    swatches,
                    selected,
                    ..
                } => {
                    if look(values.len(), swatches) == Look::Inline {
                        let widths = labels.iter().take(values.len()).map(|label| {
                            SegmentedTrack::label_width(label, &self.input_typeface, window)
                        });
                        let needed =
                            SegmentedTrack::width(metrics, widths, labels.len().min(values.len()));
                        if needed + chrome + label_floor > width {
                            self.overflow_choices.insert(index);
                        }
                    }
                    if self.choice_look(index, values.len(), swatches) == Look::Menu {
                        let label_w = self.body_width(label, window);
                        let value_w = labels
                            .iter()
                            .take(values.len())
                            .map(|text| self.body_width(text, window))
                            .fold(0.0_f32, f32::max);
                        let drop_size = scale.of(m::DROP_CHEVRON);
                        let trigger = scale.of(m::TRIGGER_GAP) + drop_size;
                        if label_w + gap + value_w + trigger > content_w {
                            self.stacked_rows.insert(index);
                            let drop_w = drop_size - chevron_bearing("chevron-down", drop_size);
                            let col_w = (content_w - gap - drop_w).floor().max(1.);
                            let shown = values
                                .iter()
                                .position(|v| v == selected)
                                .and_then(|at| labels.get(at))
                                .map_or("", String::as_str);
                            let elided_label = elide_wrapped_text(
                                label,
                                &self.input_typeface.font,
                                self.input_typeface.body,
                                col_w,
                                MENU_LABEL_MAX_LINES,
                                window,
                            );
                            let elided_value = elide_wrapped_text(
                                shown,
                                &self.input_typeface.font,
                                self.input_typeface.caption,
                                col_w,
                                MENU_VALUE_MAX_LINES,
                                window,
                            );
                            let mut value_lines = 1usize;
                            for text in labels.iter().take(values.len()) {
                                let lines = wrapped_line_count(
                                    text,
                                    &self.input_typeface.font,
                                    self.input_typeface.caption,
                                    col_w,
                                    window,
                                )
                                .min(MENU_VALUE_MAX_LINES);
                                value_lines = value_lines.max(lines);
                                if value_lines == MENU_VALUE_MAX_LINES {
                                    break;
                                }
                            }
                            if elided_label.is_some() || elided_value.is_some() || value_lines > 1 {
                                self.bounded_choice_text
                                    .insert(index, (elided_label, elided_value, value_lines));
                            }
                        }
                    }
                }
                Row::Action {
                    id,
                    label,
                    value,
                    chevron,
                    ..
                } if id != flea::ui_logic_plugin_settings::flux::FOLDER_ID => {
                    let chev_size = scale.of(m::CHEVRON);
                    let chevron_w = if *chevron {
                        chev_size - chevron_bearing("chevron-right", chev_size) + gap
                    } else {
                        0.
                    };
                    let avail = (content_w - chevron_w).max(0.);
                    let label_w = self.body_width(label, window);
                    if value.is_empty() {
                        if label_w > avail {
                            self.stacked_rows.insert(index);
                        }
                    } else {
                        let value_w = self.body_width(value, window);
                        if label_w > label_cap || label_w + gap + value_w > avail {
                            self.stacked_rows.insert(index);
                        }
                    }
                }
                Row::Fact { text, value } => {
                    let label_w = self.body_width(text, window);
                    if value.is_empty() {
                        if label_w > content_w {
                            self.stacked_rows.insert(index);
                        }
                    } else {
                        let value_w = self.body_width(value, window);
                        if label_w + gap + value_w > content_w
                            && (self.page.facts_right()
                                || value_w <= content_w
                                || label_w + gap + min_value > content_w)
                        {
                            self.stacked_rows.insert(index);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
