//! Responsive fit and narrow-pane stacking measurements for plugin settings rows.
use super::PluginsPane;
use crate::controls::SegmentedTrack;
use crate::g2::plugin_settings::dropdown::{look, Look};
use crate::g2::plugin_settings::mark::metrics as m;
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{TextRun, Window};

impl PluginsPane {
    fn body_width(&self, text: &str, window: &Window) -> f32 {
        let run = TextRun {
            len: text.len(),
            font: self.input_typeface.font.clone(),
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .layout_line(text, self.input_typeface.body, &[run], None)
                .width,
        )
    }

    pub(super) fn measure_choice_fit(&mut self, window: &Window) {
        let scale = self.scale();
        let metrics = scale.segments();
        let width = self
            .pane_width
            .unwrap_or_else(|| window.viewport_size().width.into());
        let gap = scale.of(m::GAP);
        let content_w = width - 2. * scale.of(m::PAD_X) - f32::from(self.indent());
        let chrome = 2. * scale.of(m::PAD_X) + gap + f32::from(self.indent());
        let label_floor =
            f32::from(self.input_typeface.body) * crate::g2::settings_pages::geometry::LABEL_FLOOR;
        let min_value = scale.of(m::MIN_VALUE);
        self.overflow_choices.clear();
        self.stacked_rows.clear();
        for (index, row) in self.page.rows().iter().enumerate() {
            match row {
                Row::Choice {
                    label,
                    labels,
                    values,
                    swatches,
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
                        let trigger = scale.of(m::TRIGGER_GAP) + scale.of(m::DROP_CHEVRON);
                        if label_w + gap + value_w + trigger > content_w {
                            self.stacked_rows.insert(index);
                        }
                    }
                }
                Row::Action {
                    id,
                    label,
                    value,
                    chevron,
                    ..
                } if !value.is_empty() && id != flea::ui_logic_plugin_settings::flux::FOLDER_ID => {
                    let chevron_w = if *chevron {
                        scale.of(m::CHEVRON) + gap
                    } else {
                        0.
                    };
                    let avail = content_w - chevron_w;
                    let label_w = self.body_width(label, window);
                    let value_w = self.body_width(value, window);
                    if label_w + gap + value_w.min(min_value) > avail
                        || (label_w + gap + value_w > avail && value_w <= avail)
                    {
                        self.stacked_rows.insert(index);
                    }
                }
                Row::Fact { text, value } if !value.is_empty() => {
                    let label_w = self.body_width(text, window);
                    let value_w = self.body_width(value, window);
                    if label_w + gap + value_w.min(min_value) > content_w {
                        self.stacked_rows.insert(index);
                    }
                }
                _ => {}
            }
        }
    }
}
