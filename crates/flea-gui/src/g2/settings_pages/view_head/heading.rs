//! Group heading casing, letter-spacing, and narrow-pane wrapping helpers for SettingsView.
use crate::g2::settings_pages::{
    geometry::{self as g, PAD_X},
    marks::{spaceable, tracked_line_count, washed, washed_wrapped},
    seams::Ink,
    view::SettingsView,
};
use crate::g2::status_feedback::caption::caseless;
use flea::ui_logic_settings_pages::{caps, rows::Row};
use gpui::{prelude::*, px, Div, Font, FontWeight, TextRun, Window};

impl SettingsView {
    /// A heading's letter spacing: the boards' 0.14em, or none in a caseless language, whose tracking would cut its script apart.
    pub(in crate::g2::settings_pages) fn heading_spacing(&self) -> f32 {
        if caseless(self.panel.catalog.language()) {
            0.
        } else {
            f32::from(self.typeface.caption) * 0.14
        }
    }

    /// A heading in the capitals its language writes, spaced as the boards space it; a typed run keeps its wash.
    pub(in crate::g2::settings_pages) fn heading(
        &self,
        label: &str,
        run: Option<(usize, usize)>,
        lifted: bool,
        ink: &Ink,
    ) -> Div {
        let (text, run) = heading_text(label, run, self.panel.catalog.language());
        washed(&text, run, lifted, ink.wash14, self.heading_spacing())
            .when(run.is_some() && !lifted, |title| {
                title.text_color(ink.matched_heading())
            })
    }

    /// A narrow group heading wrapped within `max_width`, keeping tracking and search match washes intact.
    pub(in crate::g2::settings_pages) fn heading_wrapped(
        &self,
        label: &str,
        run: Option<(usize, usize)>,
        lifted: bool,
        ink: &Ink,
        max_width: f32,
    ) -> Div {
        let (text, run) = heading_text(label, run, self.panel.catalog.language());
        washed_wrapped(
            &text,
            run,
            lifted,
            ink.wash14,
            self.heading_spacing(),
            max_width,
        )
        .when(run.is_some() && !lifted, |title| {
            title.text_color(ink.matched_heading())
        })
    }

    /// Horizontal width available to a group heading inside `width`, excluding trailing controls.
    pub(in crate::g2::settings_pages) fn heading_room(
        &self,
        row: &Row,
        section: Option<&str>,
        width: f32,
        window: &Window,
    ) -> f32 {
        let s = self.panel.scale;
        let inner = (width - 2. * s.of(PAD_X)).max(0.);
        let trailing = if let Some(section) = section {
            self.shaped(section.to_owned(), self.typeface.caption, window) + s.of(g::GAP)
        } else if row.master {
            let value = row.value.resolve(&self.panel.catalog);
            let spacing = self.heading_spacing();
            let val_w = if spacing > 0. && value.chars().all(spaceable) {
                self.shaped(value.clone(), self.typeface.caption, window)
                    + value.chars().count() as f32 * spacing
            } else {
                self.shaped(value, self.typeface.caption, window)
            };
            val_w + s.of(g::GAP) + s.even(g::CHECK) + s.of(g::GAP)
        } else if !row.action.is_empty() {
            let label = row.value.resolve(&self.panel.catalog);
            let text_w = self.shaped(label, self.typeface.caption, window);
            2. * s.of(9.) + s.of(12.) + s.of(8.) + text_w + s.of(g::GAP)
        } else {
            0.
        };
        (inner - trailing).max(s.of(60.))
    }

    /// Wrapped line count for a `Kind::Group` heading at `width`.
    pub(in crate::g2::settings_pages) fn heading_lines(
        &self,
        row: &Row,
        section: Option<&str>,
        width: f32,
        window: &Window,
    ) -> usize {
        let room = self.heading_room(row, section, width, window);
        let label = row.label.resolve(&self.panel.catalog);
        let (text, _) = heading_text(&label, None, self.panel.catalog.language());
        let spacing = self.heading_spacing();
        let bold = Font {
            weight: FontWeight::BOLD,
            ..self.typeface.font.clone()
        };
        if spacing > 0. && text.chars().all(spaceable) {
            return tracked_line_count(&text, &bold, self.typeface.caption, spacing, room, window);
        }
        let run = TextRun {
            len: text.len(),
            font: bold,
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_text(
                text.into(),
                self.typeface.caption,
                &[run],
                Some(px(room.max(1.))),
                None,
            )
            .map(|lines| {
                lines
                    .iter()
                    .map(|line| line.wrap_boundaries().len() + 1)
                    .sum::<usize>()
                    .max(1)
            })
            .unwrap_or(1)
    }
}

/// A heading as its language writes it, with its typed run in characters: capitals, or in a caseless language the plain string, even where a string falls back to English.
pub(in crate::g2::settings_pages) fn heading_text(
    label: &str,
    run: Option<(usize, usize)>,
    language: &str,
) -> (String, Option<(usize, usize)>) {
    if caseless(language) {
        return (label.to_owned(), run);
    }
    let upper = |text: &str| caps::heading(text, language);
    let Some((start, length)) = run else {
        return (upper(label), None);
    };
    // Capitals can change a run's length, as ß does, so each part is set in capitals on its own.
    let at = |chars: usize| {
        label
            .char_indices()
            .nth(chars)
            .map_or(label.len(), |(byte, _)| byte)
    };
    let (from, to) = (at(start), at(start + length));
    let (head, piece, tail) = (
        upper(&label[..from]),
        upper(&label[from..to]),
        upper(&label[to..]),
    );
    let run = (head.chars().count(), piece.chars().count());
    (format!("{head}{piece}{tail}"), Some(run))
}
