//! Group heading casing, letter-spacing, and narrow-pane wrapping helpers for SettingsView.
use crate::g2::settings_pages::{
    geometry::{self as g, PAD_X},
    marks::{spaceable, tracked_line_count, washed, washed_wrapped},
    seams::Ink,
    view::SettingsView,
};
use crate::g2::status_feedback::caption::caseless;
use flea::ui_logic_settings_pages::{caps, rows::Row};
use gpui::{div, prelude::*, px, Div, Font, FontWeight, SharedString, Stateful, TextRun, Window};

/// Shared layout decision for a `Kind::Group` heading, reused by paint and height/scroll geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::g2::settings_pages) struct GroupHeadingLayout {
    pub text_lines: usize,
    pub kind: g::GroupLayoutKind,
    pub wrap_room: Option<f32>,
}

impl GroupHeadingLayout {
    pub(in crate::g2::settings_pages) fn stacked(self) -> bool {
        matches!(
            self.kind,
            g::GroupLayoutKind::StackedAction | g::GroupLayoutKind::StackedSection
        )
    }
}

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

    /// A narrow group heading wrapped within `max_width`, keeping tracking, RTL alignment, and search match washes intact.
    pub(in crate::g2::settings_pages) fn heading_wrapped(
        &self,
        label: &str,
        run: Option<(usize, usize)>,
        lifted: bool,
        ink: &Ink,
        max_width: f32,
    ) -> Div {
        let (text, run) = heading_text(label, run, self.panel.catalog.language());
        let rtl =
            crate::locale_geometry::Direction::from_locale(self.panel.catalog.locale()).is_rtl();
        washed_wrapped(
            &text,
            run,
            lifted,
            ink.wash14,
            self.heading_spacing(),
            max_width,
            rtl,
        )
        .when(run.is_some() && !lifted, |title| {
            title.text_color(ink.matched_heading())
        })
    }

    /// Clamped borderless action plate rendered in a `Kind::Group` heading band.
    pub(in crate::g2::settings_pages) fn group_action_plate(
        &self,
        row: &Row,
        ink: &Ink,
        corner: f32,
        selected: bool,
        indexed: bool,
    ) -> Stateful<Div> {
        let s = self.panel.scale;
        let colors = ink.controls;
        let active = selected && indexed && self.panel.query.is_none() && !self.panel.editing_tag();
        let pill_h = s.segment_pill().max(crate::controls::HIT_MIN);
        crate::controls::secondary_plate_on_row(
            div()
                .id("settings-group-action")
                .debug_selector(|| "settings-group-action".into())
                .max_w_full()
                .min_w(px(crate::controls::HIT_MIN))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(s.of(8.)))
                .h(px(pill_h))
                .px(px(s.of(9.)))
                .child(crate::g2::settings_pages::marks::inherited_mark(
                    "plus",
                    s.of(12.),
                ))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pt(px(1.))
                        .child(SharedString::from(row.value.resolve(&self.panel.catalog))),
                ),
            colors,
            corner,
            active,
            selected && !active,
        )
    }

    fn bold_heading_font(&self) -> Font {
        Font {
            weight: FontWeight::BOLD,
            ..self.typeface.font.clone()
        }
    }

    fn bold_heading_run(&self, len: usize) -> TextRun {
        TextRun {
            len,
            font: self.bold_heading_font(),
            ..Default::default()
        }
    }

    /// Natural single-line width of a group heading at the current typeface and tracking.
    fn heading_natural_width(&self, row: &Row, window: &Window) -> f32 {
        let label = row.label.resolve(&self.panel.catalog);
        let (text, _) = heading_text(&label, None, self.panel.catalog.language());
        let spacing = self.heading_spacing();
        let run = self.bold_heading_run(text.len());
        let base = f32::from(
            window
                .text_system()
                .layout_line(&text, self.typeface.caption, &[run], None)
                .width,
        );
        if spacing > 0. && text.chars().all(spaceable) {
            base + text.chars().count() as f32 * spacing
        } else {
            base
        }
    }

    fn group_action_width(&self, row: &Row, window: &Window) -> f32 {
        let s = self.panel.scale;
        let label = row.value.resolve(&self.panel.catalog);
        let text_w = self.shaped(label, self.typeface.caption, window);
        2. * s.of(9.) + s.of(12.) + s.of(8.) + text_w
    }

    /// Single shared layout decision for a `Kind::Group` heading (paint, height, and scroll geometry).
    pub(in crate::g2::settings_pages) fn group_heading_layout(
        &self,
        row: &Row,
        section: Option<&str>,
        width: f32,
        window: &Window,
    ) -> GroupHeadingLayout {
        let s = self.panel.scale;
        let inner = (width - 2. * s.of(PAD_X)).max(0.);
        let (kind, room) = if let Some(section) = section {
            let section_w = self.shaped(section.to_owned(), self.typeface.caption, window);
            let stacked = self.heading_natural_width(row, window)
                + s.of(g::GAP)
                + section_w
                + g::LAYOUT_SLACK
                > inner;
            if stacked {
                (g::GroupLayoutKind::StackedSection, inner.max(1.))
            } else {
                (
                    g::GroupLayoutKind::Plain,
                    (inner - (section_w + s.of(g::GAP))).max(1.),
                )
            }
        } else if row.master {
            let value = row.value.resolve(&self.panel.catalog);
            let spacing = self.heading_spacing();
            let val_w = if spacing > 0. && value.chars().all(spaceable) {
                self.shaped(value.clone(), self.typeface.caption, window)
                    + value.chars().count() as f32 * spacing
            } else {
                self.shaped(value, self.typeface.caption, window)
            };
            let trailing = val_w + s.of(g::GAP) + s.even(g::CHECK) + s.of(g::GAP);
            (
                g::GroupLayoutKind::Master,
                (inner - trailing).max(s.of(60.)),
            )
        } else if !row.action.is_empty() {
            let action_w = self.group_action_width(row, window);
            let stacked =
                self.heading_natural_width(row, window) + s.of(g::GAP) + action_w + g::LAYOUT_SLACK
                    > inner;
            if stacked {
                (g::GroupLayoutKind::StackedAction, inner.max(1.))
            } else {
                (
                    g::GroupLayoutKind::InlineAction,
                    (inner - (action_w + s.of(g::GAP))).max(s.of(60.)),
                )
            }
        } else {
            (g::GroupLayoutKind::Plain, inner.max(s.of(60.)))
        };
        let text_lines = self.heading_text_lines(row, room, window);
        GroupHeadingLayout {
            text_lines,
            kind,
            wrap_room: (text_lines > 1).then_some(room),
        }
    }

    /// Wrapped text line count for a `Kind::Group` heading within `room`.
    pub(in crate::g2::settings_pages) fn heading_text_lines(
        &self,
        row: &Row,
        room: f32,
        window: &Window,
    ) -> usize {
        let label = row.label.resolve(&self.panel.catalog);
        let (text, _) = heading_text(&label, None, self.panel.catalog.language());
        let spacing = self.heading_spacing();
        if spacing > 0. && text.chars().all(spaceable) {
            return tracked_line_count(
                &text,
                &self.bold_heading_font(),
                self.typeface.caption,
                spacing,
                room,
                window,
            );
        }
        let run = self.bold_heading_run(text.len());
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
