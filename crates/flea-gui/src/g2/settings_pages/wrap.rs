//! The wrap pieces of a Settings label its room keeps whole, matching GPUI line breaks so no piece splits inside itself.
use super::{geometry::LABEL_LINES, view::SettingsView};
use flea::ui_logic_settings_pages::{
    rows::{Kind, Row},
    Text,
};
use gpui::{px, Font, FontWeight, TextRun, Window};
use unicode_segmentation::UnicodeSegmentation;

pub(in crate::g2) mod label;

/// Counts wrapped lines for `text` at `font`/`size` inside `max_w`, returning at least 1.
pub(in crate::g2) fn wrapped_line_count(
    text: &str,
    font: &Font,
    size: gpui::Pixels,
    max_w: f32,
    window: &Window,
) -> usize {
    if text.is_empty() {
        return 1;
    }
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    };
    window
        .text_system()
        .shape_text(
            text.to_owned().into(),
            size,
            &[run],
            Some(px(max_w.floor().max(1.))),
            None,
        )
        .map_or(1, |lines| {
            lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum::<usize>()
                .max(1)
        })
}

impl SettingsView {
    /// Populates shaped per-line layout measurements before painting rows.
    pub(super) fn layout_line(
        &self,
        line: &mut super::draw::Line<'_>,
        width: f32,
        window: &Window,
    ) {
        line.segment = line.row.kind == Kind::Choice && self.fits(line.row, width, window);
        let room = self.room(line.row, line.segment, width, window);
        line.summary = self.summary(line.row, room.value, window);
        if matches!(
            line.row.kind,
            Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
        ) && !line.row.elide_right
        {
            let (lines, elided) = self.label_layout(line.row, line.bold_run(), room.label, window);
            line.label_lines = lines;
            line.label_elided = elided;
        }
        line.room = Some(room);
        super::draw::user_keys::measure(line, &self.typeface, &self.panel.catalog, window, width);
        if line.row.kind == Kind::Group {
            let lines = self.heading_lines(line.row, line.section.as_deref(), width, window);
            if lines > 1 {
                line.heading_room =
                    Some(self.heading_room(line.row, line.section.as_deref(), width, window));
            }
        }
        if line.row.kind == Kind::Hint && !line.row.elide_right {
            line.units = self.hint_units(line.row, width, window);
        }
    }

    /// Shapes every hint and colliding label at the pane's width, with each row's bold search run, so heights match the drawn wraps in any language and size.
    pub(super) fn measure<'r>(
        &self,
        rows: impl IntoIterator<Item = (&'r Row, Option<(usize, usize)>)>,
        width: f32,
        window: &Window,
    ) -> Vec<usize> {
        rows.into_iter()
            .map(|(row, bold)| {
                if row.kind == Kind::Group {
                    return self.heading_lines(row, None, width, window);
                }
                if row.kind == Kind::KeyPreview {
                    use super::draw::user_keys;
                    let catalog = &self.panel.catalog;
                    let user = row.id == flea::ui_logic_settings_pages::pages::USER_KEYS;
                    let keys = user_keys::keys_width(row, user, &self.typeface, catalog, window);
                    let columns =
                        user_keys::columns(row, keys, &self.typeface, catalog, width, window);
                    return row.items.len().div_ceil(columns);
                }
                if matches!(
                    row.kind,
                    Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
                ) && !row.elide_right
                {
                    let segment = row.kind == Kind::Choice && self.fits(row, width, window);
                    let room = self.room(row, segment, width, window);
                    let label = self.label_lines_in(row, bold, room.label, window);
                    if let Some(extra) = self.stacked_lines(row, room, window) {
                        return label + extra;
                    }
                    return label.max(self.summary_lines(row, width, window));
                }
                if row.kind != Kind::Hint || row.elide_right {
                    return 1;
                }
                // Each unit is shaped whole, as the pane places it, and packed into lines.
                let units = self.hint_units(row, width, window);
                let widths: Vec<f32> = units
                    .iter()
                    .map(|unit| self.unit_width(unit, window))
                    .collect();
                super::geometry::hint_line_count(&widths, self.hint_room(row, width))
            })
            .collect()
    }

    /// Extra wrapped lines for a stacked value or stacked secondary caption, when stacked.
    pub(super) fn stacked_lines(
        &self,
        row: &Row,
        room: super::geometry::Room,
        window: &Window,
    ) -> Option<usize> {
        if room.stacked {
            let value = row.value.resolve(&self.panel.catalog);
            Some(self.body_lines(&value, room.value, window))
        } else if room.stacked_caption {
            let cap = row.caption.resolve(&self.panel.catalog);
            Some(self.caption_lines(&cap, room.caption, window))
        } else {
            None
        }
    }

    /// Count body lines with the same face and whole-pixel width used to paint them.
    pub(super) fn body_lines(&self, text: &str, width: f32, window: &Window) -> usize {
        wrapped_line_count(text, &self.typeface.font, self.typeface.body, width, window)
    }

    /// Count caption lines with the same face and whole-pixel width used to paint them.
    pub(super) fn caption_lines(&self, text: &str, width: f32, window: &Window) -> usize {
        let f = &self.typeface;
        wrapped_line_count(text, &f.font, f.caption, width, window)
    }

    /// Keep each column name whole and replace separators at line breaks.
    pub(super) fn summary(&self, row: &Row, width: f32, window: &Window) -> Vec<String> {
        let Text::List(items) = &row.value else {
            return Vec::new();
        };
        let catalog = &self.panel.catalog;
        let fits = |text| self.shaped(text, self.typeface.body, window) <= width.floor();
        if fits(row.value.resolve(catalog))
            || items
                .iter()
                .any(|item| self.longest_word(&item.resolve(catalog), window) > width)
        {
            return Vec::new();
        }
        let separator = catalog.tr("settings.list.separator");
        let mut lines: Vec<String> = Vec::new();
        for item in items {
            let name = item.resolve(catalog);
            if let Some(last) = lines.last_mut() {
                let joined = format!("{last}{separator}{name}");
                if fits(joined.clone()) {
                    *last = joined;
                    continue;
                }
            }
            lines.push(name);
        }
        lines
    }

    pub(super) fn summary_lines(&self, row: &Row, width: f32, window: &Window) -> usize {
        if !matches!(row.value, Text::List(_)) {
            return 1;
        }
        let room = self.room(row, false, width, window).value;
        self.summary(row, room, window)
            .iter()
            .map(|line| self.body_lines(line, room, window))
            .sum::<usize>()
            .max(1)
    }

    /// Values and captions yield enough room for the complete label within the existing two-line row.
    pub(super) fn label_width(&self, label: &str, window: &Window) -> f32 {
        let mut low = self.longest_word(label, window);
        let mut high = self
            .shaped(label.to_owned(), self.typeface.body, window)
            .max(low);
        if high.ceil() - low.floor() <= 1. {
            return high.ceil();
        }
        let run = TextRun {
            len: label.len(),
            font: Font {
                weight: FontWeight::BOLD,
                ..self.typeface.font.clone()
            },
            ..Default::default()
        };
        let shared: gpui::SharedString = label.to_owned().into();
        // Search only whole layout pixels; the room calculation adds its own rounding slack.
        while high.ceil() - low.floor() > 1. {
            let width = ((low + high) / 2.).floor();
            let fits = window
                .text_system()
                .shape_text(
                    shared.clone(),
                    self.typeface.body,
                    std::slice::from_ref(&run),
                    Some(px(width)),
                    None,
                )
                .is_ok_and(|lines| {
                    lines
                        .iter()
                        .map(|line| line.wrap_boundaries().len() + 1)
                        .sum::<usize>()
                        <= LABEL_LINES
                });
            if fits {
                high = width;
            } else {
                low = width + 1.;
            }
        }
        high.ceil()
    }
}

/// Raises an isolated-piece width floor until GPUI wraps the full label only between pieces.
pub(super) fn min_unbroken_width(
    label: &str,
    pieces: &[&str],
    font: Font,
    size: gpui::Pixels,
    base: f32,
    window: &Window,
) -> f32 {
    if pieces.len() <= 1 {
        return base;
    }
    let run = TextRun {
        len: label.len(),
        font,
        ..Default::default()
    };
    let shaper = window.text_system();
    let full = f32::from(
        shaper
            .layout_line(label, size, std::slice::from_ref(&run), None)
            .width,
    )
    .ceil();
    let ranges: Vec<_> = pieces
        .iter()
        .map(|piece| {
            let start = piece.as_ptr() as usize - label.as_ptr() as usize;
            start..start + piece.len()
        })
        .collect();
    let shared: gpui::SharedString = label.to_owned().into();
    let mut width = base;
    while width < full {
        let Ok(lines) = shaper.shape_text(
            shared.clone(),
            size,
            std::slice::from_ref(&run),
            Some(px(width)),
            None,
        ) else {
            break;
        };
        let split = lines.iter().any(|line| {
            line.wrap_boundaries().iter().any(|boundary| {
                line.unwrapped_layout
                    .runs
                    .get(boundary.run_ix)
                    .and_then(|run| run.glyphs.get(boundary.glyph_ix))
                    .is_some_and(|glyph| {
                        ranges
                            .iter()
                            .any(|range| range.start < glyph.index && glyph.index < range.end)
                    })
            })
        });
        if !split {
            break;
        }
        width += 1.;
    }
    width
}

/// Settings label pieces, following GPUI's UAX #14 breaks for the scripts and marks in the catalogs.
pub(super) fn unbroken(label: &str) -> Vec<&str> {
    let mut start = 0;
    let mut previous = ' ';
    let mut before_previous = ' ';
    let mut pieces = Vec::new();
    for (at, grapheme) in label.grapheme_indices(true) {
        let Some(letter) = grapheme.chars().next() else {
            continue;
        };
        if letter == ' ' {
            continue;
        }
        let separated = label[..at].ends_with(' ');
        if at > start && breaks_between(before_previous, previous, letter, separated) {
            pieces.extend(piece(&label[start..at]));
            start = at;
        }
        before_previous = previous;
        previous = letter;
    }
    pieces.extend(piece(&label[start..]));
    pieces
}

fn piece(text: &str) -> Option<&str> {
    // Bidi isolate controls at a piece's edges carry direction but take no label room.
    let text = text.trim_matches(|letter| matches!(letter, ' ' | '\u{2066}'..='\u{2069}'));
    (!text.is_empty()).then_some(text)
}

// Opening punctuation stays with the next glyph and closing marks with the preceding glyph.
const OPEN: &str =
    "([{\u{a1}\u{bf}\u{201e}\u{3008}\u{300a}\u{300c}\u{300e}\u{3010}\u{ff08}\u{ff3b}\u{ff5b}";
const CLOSE: &str = ")]}!?.,:;/\u{3001}\u{3002}\u{3009}\u{300b}\u{300d}\u{300f}\u{3011}\u{ff01}\u{ff09}\u{ff0c}\u{ff0e}\u{ff1f}\u{ff3d}\u{ff5d}";
const QUOTE: &str = "\"'\u{ab}\u{bb}\u{2018}\u{2019}\u{201c}\u{201d}";
const GLUE: &str = "\u{a0}\u{2011}\u{202f}\u{2060}\u{feff}";

fn breaks_between(before_left: char, left: char, right: char, separated: bool) -> bool {
    if OPEN.contains(left) || CLOSE.contains(right) {
        return false;
    }
    if separated {
        return !(QUOTE.contains(left) && OPEN.contains(right));
    }
    if GLUE.contains(left) || GLUE.contains(right) || QUOTE.contains(left) || QUOTE.contains(right)
    {
        return false;
    }
    if matches!(right, '\u{2026}' | '\u{22ef}') {
        return false;
    }
    if matches!(left, '\u{2026}' | '\u{22ef}' | '\u{200b}') {
        return true;
    }
    if matches!(left, '/' | '-' | '|' | '\u{ad}' | '\u{2010}'..='\u{2013}') {
        // Keep numeric expressions and GPUI's Hebrew hyphen rule intact.
        return !right.is_ascii_digit() && !matches!(before_left, '\u{0590}'..='\u{05ff}');
    }
    if matches!(right, '-' | '|' | '\u{ad}' | '\u{2010}'..='\u{2013}') || nonstarter(right) {
        return false;
    }
    east_asian(left) || east_asian(right) || (hangul(left) != hangul(right))
}

fn nonstarter(letter: char) -> bool {
    matches!(
        letter,
        '\u{3005}' | '\u{301c}' | '\u{30a0}' | '\u{30fb}' | '\u{30fc}' | '\u{ff1a}' | '\u{ff1b}'
    ) || "\u{3041}\u{3043}\u{3045}\u{3047}\u{3049}\u{3063}\u{3083}\u{3085}\u{3087}\u{308e}\u{30a1}\u{30a3}\u{30a5}\u{30a7}\u{30a9}\u{30c3}\u{30e3}\u{30e5}\u{30e7}\u{30ee}\u{30f5}\u{30f6}".contains(letter)
}

fn east_asian(letter: char) -> bool {
    matches!(
        letter,
        '\u{3000}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff10}'..='\u{ff19}'
            | '\u{ff1a}' | '\u{ff1b}' | '\u{ff0c}' | '\u{ff21}'..='\u{ff3a}' | '\u{ff41}'..='\u{ff5a}' | '\u{20000}'..='\u{323af}'
    )
}

fn hangul(letter: char) -> bool {
    matches!(
        letter,
        '\u{1100}'..='\u{11ff}' | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}'
    )
}
