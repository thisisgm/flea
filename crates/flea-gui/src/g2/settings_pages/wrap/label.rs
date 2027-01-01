use super::{wrapped_line_count, Kind, Row, SettingsView, Text, LABEL_LINES};
use gpui::{px, Font, FontWeight, SharedString, TextRun, Window};

const EXPANDED_LABEL_LINES: usize = 5;

impl SettingsView {
    pub(in crate::g2::settings_pages) fn body_lines(
        &self,
        text: &str,
        w: f32,
        win: &Window,
    ) -> usize {
        wrapped_line_count(text, &self.typeface.font, self.typeface.body, w, win)
    }

    pub(in crate::g2::settings_pages) fn caption_lines(
        &self,
        text: &str,
        w: f32,
        win: &Window,
    ) -> usize {
        wrapped_line_count(text, &self.typeface.font, self.typeface.caption, w, win)
    }

    /// Measures already laid-out lines, reusing their precomputed room, label, summary, and hint layout.
    pub(in crate::g2::settings_pages) fn measure_lines(
        &self,
        lines: &[super::super::draw::Line<'_>],
        width: f32,
        window: &Window,
    ) -> Vec<usize> {
        lines
            .iter()
            .map(|line| {
                let row = line.row;
                if row.kind == Kind::Group {
                    return self.heading_lines(row, line.section.as_deref(), width, window);
                }
                if row.kind == Kind::KeyPreview {
                    return row.items.len().div_ceil(line.key_columns);
                }
                if row.kind == Kind::HiddenDevice {
                    return if line.hidden.as_ref().is_some_and(|h| h.two_line) {
                        2
                    } else {
                        1
                    };
                }
                if matches!(
                    row.kind,
                    Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
                ) && !row.elide_right
                {
                    let room = line
                        .room
                        .unwrap_or_else(|| self.room(row, line.segment, width, window));
                    let label = line.label_lines.max(1);
                    if let Some(extra) = self.stacked_lines(row, room, window) {
                        return label + extra;
                    }
                    let summary = if matches!(row.value, Text::List(_)) {
                        line.summary
                            .iter()
                            .map(|text| self.body_lines(text, room.value, window))
                            .sum::<usize>()
                            .max(1)
                    } else {
                        1
                    };
                    return label.max(summary);
                }
                if row.kind != Kind::Hint || row.elide_right {
                    return 1;
                }
                let widths: Vec<f32> = line
                    .units
                    .iter()
                    .map(|unit| self.unit_width(unit, window))
                    .collect();
                super::super::geometry::hint_line_count(&widths, self.hint_room(row, width))
            })
            .collect()
    }

    /// A control row's label lines: one, or as GPUI wraps it in the room its control leaves; a room narrower than its longest word, or a wrap past LABEL_LINES, keeps one elided line, since a wrap there stacks a word or a letter a line; `bold` is a search hit's run in characters, shaped in the bold the lifted hit draws.
    #[cfg(test)]
    pub(in crate::g2::settings_pages) fn label_lines(
        &self,
        row: &Row,
        bold: Option<(usize, usize)>,
        width: f32,
        window: &Window,
    ) -> usize {
        let segment = row.kind == super::Kind::Choice && self.fits(row, width, window);
        self.label_lines_in(
            row,
            bold,
            self.room(row, segment, width, window).label,
            window,
        )
    }

    pub(in crate::g2::settings_pages) fn label_lines_in(
        &self,
        row: &Row,
        bold: Option<(usize, usize)>,
        room: f32,
        window: &Window,
    ) -> usize {
        self.label_layout(row, bold, room, window).0
    }

    /// Returns `(line_count, elided_text)` for a control label in `room`.
    /// Labels wider than `LABEL_LINES` elide on line `LABEL_LINES` to preserve distinguishing words.
    pub(in crate::g2::settings_pages) fn label_layout(
        &self,
        row: &Row,
        bold: Option<(usize, usize)>,
        room: f32,
        window: &Window,
    ) -> (usize, Option<String>) {
        let label = row.label.resolve(&self.panel.catalog);
        if room < self.longest_word(&label, window) {
            return (1, None);
        }
        let runs = self.label_runs(&label, bold);
        let one = window.text_system().shape_line(
            SharedString::from(label.clone()),
            self.typeface.body,
            &runs,
            None,
        );
        if f32::from(one.width) <= room {
            return (1, None);
        }
        let allow_more = room >= self.panel.scale.of(100.)
            && (matches!(row.kind, Kind::Check | Kind::Fact)
                || (row.kind == Kind::Action
                    && !matches!(row.value, Text::List(_))
                    && row.id != "startFolder"));
        let max_lines = if allow_more {
            EXPANDED_LABEL_LINES
        } else {
            LABEL_LINES
        };
        window
            .text_system()
            .shape_text(
                label.clone().into(),
                self.typeface.body,
                &runs,
                Some(px(room.max(1.))),
                None,
            )
            .map(|lines| {
                let count = lines
                    .iter()
                    .map(|line| line.wrap_boundaries().len() + 1)
                    .sum::<usize>();
                if count <= max_lines {
                    return (count, None);
                }
                if room < self.panel.scale.of(80.) {
                    return (1, None);
                }
                let limit_byte = wrap_limit_byte(&lines, label.len(), max_lines);
                match self.elide_to_limit(&label, bold, room, limit_byte, max_lines, window) {
                    Some(elided) => (max_lines, Some(elided)),
                    None => (1, None),
                }
            })
            .unwrap_or_else(|error| {
                // A label that cannot be shaped is measured as one line, and the log names the row and the cause.
                eprintln!(
                    "flea-gui: Settings row {} label did not shape at {room}px: {error}",
                    row.id
                );
                (1, None)
            })
    }

    fn label_runs(&self, label: &str, bold: Option<(usize, usize)>) -> Vec<TextRun> {
        let at = |chars: usize| {
            label
                .char_indices()
                .nth(chars)
                .map_or(label.len(), |(byte, _)| byte)
        };
        let (from, to) = bold.map_or((0, 0), |(start, length)| (at(start), at(start + length)));
        let run = |len: usize, weight: FontWeight| TextRun {
            len,
            font: Font {
                weight,
                ..self.typeface.font.clone()
            },
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        [
            run(from, self.typeface.font.weight),
            run(to - from, FontWeight::BOLD),
            run(label.len() - to, self.typeface.font.weight),
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect()
    }

    fn elide_to_limit(
        &self,
        label: &str,
        bold: Option<(usize, usize)>,
        room: f32,
        limit_byte: usize,
        max_lines: usize,
        window: &Window,
    ) -> Option<String> {
        elide_prefix(
            label,
            self.typeface.body,
            room,
            limit_byte,
            max_lines,
            |candidate| self.label_runs(candidate, bold),
            window,
        )
    }
}

fn elide_prefix(
    text: &str,
    size: gpui::Pixels,
    room: f32,
    limit_byte: usize,
    max_lines: usize,
    runs_for: impl Fn(&str) -> Vec<TextRun>,
    window: &Window,
) -> Option<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let prefix = text.get(..limit_byte).unwrap_or(text);
    let mut cuts: Vec<usize> = prefix.grapheme_indices(true).map(|(i, _)| i).collect();
    cuts.push(prefix.len());
    let width = Some(px(room.max(1.)));
    for &end in cuts.iter().rev() {
        let trimmed = prefix[..end].trim_end();
        if trimmed.is_empty() {
            break;
        }
        let candidate = format!("{trimmed}\u{2026}");
        let runs = runs_for(&candidate);
        let Ok(lines) =
            window
                .text_system()
                .shape_text(candidate.clone().into(), size, &runs, width, None)
        else {
            continue;
        };
        let count: usize = lines
            .iter()
            .map(|line| line.wrap_boundaries().len() + 1)
            .sum();
        if count <= max_lines {
            return Some(candidate);
        }
    }
    None
}

/// Elides `text` with a trailing ellipsis so wrapping inside `max_w` stays within `max_lines`.
pub(in crate::g2) fn elide_wrapped_text(
    text: &str,
    font: &Font,
    size: gpui::Pixels,
    max_w: f32,
    max_lines: usize,
    window: &Window,
) -> Option<String> {
    if text.is_empty() || max_lines == 0 {
        return None;
    }
    let width = Some(px(max_w.max(1.)));
    let runs_for = |s: &str| {
        vec![TextRun {
            len: s.len(),
            font: font.clone(),
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }]
    };
    let Ok(lines) = window.text_system().shape_text(
        SharedString::from(text.to_owned()),
        size,
        &runs_for(text),
        width,
        None,
    ) else {
        return None;
    };
    let total: usize = lines
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum();
    if total <= max_lines {
        return None;
    }
    let limit_byte = wrap_limit_byte(&lines, text.len(), max_lines);
    Some(
        elide_prefix(text, size, max_w, limit_byte, max_lines, runs_for, window)
            .unwrap_or_else(|| "\u{2026}".to_owned()),
    )
}

fn wrap_limit_byte(lines: &[gpui::WrappedLine], total_len: usize, max_lines: usize) -> usize {
    let mut seen_lines = 0usize;
    let mut offset = 0usize;
    for line in lines {
        let wrapped = line.wrap_boundaries();
        if seen_lines + wrapped.len() + 1 > max_lines {
            if let Some(boundary) = wrapped.get(max_lines.saturating_sub(seen_lines + 1)) {
                let glyph_at = line
                    .unwrapped_layout
                    .runs
                    .get(boundary.run_ix)
                    .and_then(|run| run.glyphs.get(boundary.glyph_ix))
                    .map(|glyph| offset + glyph.index);
                if let Some(at) = glyph_at {
                    return at.min(total_len);
                }
            }
            return offset.min(total_len);
        }
        seen_lines += wrapped.len() + 1;
        offset += line.len() + 1;
    }
    total_len
}

#[cfg(test)]
mod tests {
    use crate::g2::settings_pages::{
        panel::Panel,
        seams::{Facts, MemoryStore},
        view::SettingsView,
    };
    use crate::{list::bench, window::window_controls::tests::drive::catalog};
    use flea::jsondoc::Json;
    use gpui::{px, size};
    use std::borrow::Cow;

    #[test]
    fn narrow_pseudo_two_line_elision_preserves_distinguishing_words() {
        let mut app = bench::real_cx();
        app.update(|cx| {
            cx.text_system()
                .add_fonts(vec![Cow::Borrowed(
                    include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
                )])
                .unwrap();
        });
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(Json::Null)),
            Facts::default(),
            catalog("pseudo"),
        );
        panel.show_section("view");
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.activate_window();
            let mut view = SettingsView::new(panel, cx);
            view.typeface = bench::bench_typeface().at_base(20);
            view
        });
        cx.simulate_resize(size(px(560.), px(740.)));
        cx.update(|window, cx| window.draw(cx));
        cx.update(|window, cx| {
            let view = view.read(cx);
            for (id, word) in [
                ("rememberPerFolder", "Remember"),
                ("columnsLimit", "Columns"),
                ("columns", "Columns"),
            ] {
                let row = view.panel.rows.iter().find(|r| r.id == id).unwrap();
                let room = view.room(row, false, view.panel.pane.0, window);
                let (lines, elided) = view.label_layout(row, None, room.label, window);
                let shown = elided.unwrap_or_else(|| row.label.resolve(&view.panel.catalog));
                assert_eq!(lines, 2, "{id} should use 2 lines, got {lines} ({shown:?})");
                assert!(
                    shown.contains(word),
                    "{id} lost distinguishing word {word:?} in {shown:?}"
                );
            }
        });
        cx.update(|window, _| window.remove_window());
    }
}
