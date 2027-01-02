//! Shared row and search-line measurement reusing precomputed group heading and label layouts.
use super::{Kind, Row, SettingsView, Text};
use crate::g2::settings_pages::{
    draw::Line,
    geometry::{self as g, GroupLayoutKind},
    view_head::GroupHeadingLayout,
};
use gpui::Window;
use std::collections::HashMap;

impl SettingsView {
    /// Shapes every hint, group heading, and colliding label at the pane's width, returning line counts and per-row group layouts.
    pub(in crate::g2::settings_pages) fn measure_with_groups<'r>(
        &self,
        rows: impl IntoIterator<Item = (&'r Row, Option<(usize, usize)>)>,
        width: f32,
        window: &Window,
    ) -> (
        Vec<usize>,
        Vec<GroupLayoutKind>,
        HashMap<usize, GroupHeadingLayout>,
    ) {
        let mut line_counts = Vec::new();
        let mut group_kinds = Vec::new();
        let mut group_map = HashMap::new();
        for (idx, (row, bold)) in rows.into_iter().enumerate() {
            if row.kind == Kind::Group {
                let layout = self.group_heading_layout(row, None, width, window);
                line_counts.push(layout.text_lines);
                group_kinds.push(layout.kind);
                group_map.insert(idx, layout);
                continue;
            }
            group_kinds.push(GroupLayoutKind::Plain);
            let count = if row.kind == Kind::KeyPreview {
                use super::super::draw::user_keys;
                let catalog = &self.panel.catalog;
                let user = row.id == flea::ui_logic_settings_pages::pages::USER_KEYS;
                let keys = user_keys::keys_width(row, user, &self.typeface, catalog, window);
                let columns = user_keys::columns(row, keys, &self.typeface, catalog, width, window);
                row.items.len().div_ceil(columns)
            } else if matches!(
                row.kind,
                Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
            ) && !row.elide_right
            {
                let segment = row.kind == Kind::Choice && self.fits(row, width, window);
                let room = self.room(row, segment, width, window);
                let label = self.label_lines_in(row, bold, room.label, window);
                if let Some(extra) = self.stacked_lines(row, room, window) {
                    label + extra
                } else {
                    label.max(self.summary_lines(row, width, window))
                }
            } else if row.kind != Kind::Hint || row.elide_right {
                1
            } else {
                let units = self.hint_units(row, width, window);
                let widths: Vec<f32> = units
                    .iter()
                    .map(|unit| self.unit_width(unit, window))
                    .collect();
                g::hint_line_count(&widths, self.hint_room(row, width))
            };
            line_counts.push(count);
        }
        (line_counts, group_kinds, group_map)
    }

    #[cfg(test)]
    pub(in crate::g2::settings_pages) fn measure<'r>(
        &self,
        rows: impl IntoIterator<Item = (&'r Row, Option<(usize, usize)>)>,
        width: f32,
        window: &Window,
    ) -> Vec<usize> {
        self.measure_with_groups(rows, width, window).0
    }

    /// Measures already laid-out lines, reusing their precomputed heading, room, label, summary, and hint layouts.
    pub(in crate::g2::settings_pages) fn measure_line_heights(
        &self,
        lines: &[Line<'_>],
        width: f32,
        window: &Window,
    ) -> Vec<f32> {
        lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let row = line.row;
                let (count, group) = if row.kind == Kind::Group {
                    let layout = line.group_layout.unwrap_or_else(|| {
                        self.group_heading_layout(row, line.section.as_deref(), width, window)
                    });
                    (layout.text_lines, layout.kind)
                } else if row.kind == Kind::KeyPreview {
                    (
                        row.items.len().div_ceil(line.key_columns),
                        GroupLayoutKind::Plain,
                    )
                } else if row.kind == Kind::HiddenDevice {
                    (
                        if line.hidden.as_ref().is_some_and(|h| h.two_line) {
                            2
                        } else {
                            1
                        },
                        GroupLayoutKind::Plain,
                    )
                } else if matches!(
                    row.kind,
                    Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
                ) && !row.elide_right
                {
                    let room = line
                        .room
                        .unwrap_or_else(|| self.room(row, line.segment, width, window));
                    let label = line.label_lines.max(1);
                    let c = if let Some(extra) = self.stacked_lines(row, room, window) {
                        label + extra
                    } else {
                        let summary = if matches!(row.value, Text::List(_)) {
                            line.summary
                                .iter()
                                .map(|text| self.body_lines(text, room.value, window))
                                .sum::<usize>()
                                .max(1)
                        } else {
                            1
                        };
                        label.max(summary)
                    };
                    (c, GroupLayoutKind::Plain)
                } else if row.kind != Kind::Hint || row.elide_right {
                    (1, GroupLayoutKind::Plain)
                } else {
                    let widths: Vec<f32> = line
                        .units
                        .iter()
                        .map(|unit| self.unit_width(unit, window))
                        .collect();
                    (
                        g::hint_line_count(&widths, self.hint_room(row, width)),
                        GroupLayoutKind::Plain,
                    )
                };
                g::row_height_with_group(row, index == 0, count, group, self.panel.scale)
            })
            .collect()
    }
}
