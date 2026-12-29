use super::{Row, SettingsView, LABEL_LINES};
use gpui::{px, Font, FontWeight, SharedString, TextRun, Window};

impl SettingsView {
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
        let label = row.label.resolve(&self.panel.catalog);
        if room < self.longest_word(&label, window) {
            return 1;
        }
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
        let runs: Vec<TextRun> = [
            run(from, self.typeface.font.weight),
            run(to - from, FontWeight::BOLD),
            run(label.len() - to, self.typeface.font.weight),
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect();
        let one = window.text_system().shape_line(
            SharedString::from(label.clone()),
            self.typeface.body,
            &runs,
            None,
        );
        if f32::from(one.width) <= room {
            return 1;
        }
        window
            .text_system()
            .shape_text(
                label.into(),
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
                if count > LABEL_LINES {
                    1
                } else {
                    count
                }
            })
            .unwrap_or_else(|error| {
                // A label that cannot be shaped is measured as one line, and the log names the row and the cause.
                eprintln!(
                    "flea-gui: Settings row {} label did not shape at {room}px: {error}",
                    row.id
                );
                1
            })
    }
}
