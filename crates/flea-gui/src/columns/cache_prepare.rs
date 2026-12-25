//! Shape the name and captions that a Columns row draws.
use super::*;
use crate::row::filename;
use gpui::{Hsla, LineLayout, TextRun};
use std::{borrow::Cow, sync::Arc};

fn layout_line(text: &str, font: &Font, size: Pixels, window: &Window) -> Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().layout_line(text, size, &[run], None)
}

pub(super) fn shape(text: &str, font: &Font, size: Pixels, window: &Window) -> GlyphRun {
    GlyphRun::new(layout_line(text, font, size, window))
}

pub(crate) fn bold_runs(label: &str, spans: &[(usize, usize)], font: &Font) -> Vec<TextRun> {
    let make = |len: usize, font: &Font| TextRun {
        len,
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let bold = Font {
        weight: gpui::FontWeight::BOLD,
        ..font.clone()
    };
    let mut runs = Vec::with_capacity(spans.len() * 2 + 1);
    let mut at = 0;
    for &(start, end) in spans {
        let start = start.max(at).min(label.len());
        let end = end.min(label.len());
        if end <= start {
            continue;
        }
        if start > at {
            runs.push(make(start - at, font));
        }
        runs.push(make(end - start, &bold));
        at = end;
    }
    if label.len() > at || runs.is_empty() {
        runs.push(make(label.len().saturating_sub(at), font));
    }
    runs
}

fn shape_name(
    (label, run, glyphs): (Cow<'_, str>, Option<(usize, usize)>, Arc<LineLayout>),
    source: &str,
    letters: &[(usize, usize)],
    rtl: bool,
) -> (GlyphRun, Option<MatchedName>) {
    let matched = run.map(|run| {
        let (drawn, indices) = filename::display_elided(source, &label, rtl);
        let label = match drawn {
            Cow::Owned(drawn) => drawn,
            Cow::Borrowed(_) => label.into_owned(),
        };
        let mapped: Vec<_> = row::letters_drawn(source, letters, run)
            .into_iter()
            .map(|range| indices.span(range))
            .collect();
        let washes = filename::washes(&glyphs, &mapped, rtl);
        MatchedName {
            label,
            letters: mapped,
            washes,
            bold: OnceCell::new(),
        }
    });
    (GlyphRun::new(glyphs), matched)
}

/// Shapes one row once, the name middle-elided to its cells first so no long name is shaped whole.
pub(super) fn prepare(
    index: usize,
    row: Row<'_>,
    clipped: bool,
    walk: Option<Size>,
    shaping: &Shaping,
    (advance, window): (f32, &Window),
) -> Prepared {
    let take = if clipped { shaping.clip_cells } else { 0 };
    let plain_cells = if clipped {
        shaping.plain_cells.min(shaping.chevron_cells)
    } else {
        shaping.plain_cells
    };
    let shown = row::shown_name(row.name());
    let path = shown.as_ref();
    let name = if shaping.locating {
        flea::ui_logic_file_search::base(path)
    } else {
        path
    };
    let location_label = if shaping.locating {
        let location = crate::g2::file_search::run::location(
            path,
            "",
            "",
            flea::ui_logic_file_search::Scope::Folder,
        );
        // The location leaves the clip slot, its own gap and one cell of name before the mark.
        let cells = (shaping.plain_cells / 2).min(plain_cells.saturating_sub(take + 2));
        if cells == 0 {
            String::new()
        } else {
            row::right_elide(&location, cells).into_owned()
        }
    } else {
        String::new()
    };
    let reserved = if location_label.is_empty() {
        0
    } else {
        location_label.chars().map(row::cells_of).sum::<usize>() + 1
    };
    let budget = |cells: usize| cells.saturating_sub(take).saturating_sub(reserved);
    let jump_hit = shaping
        .jump_matches
        .as_deref()
        .is_none_or(|rows| rows.binary_search(&index).is_ok());
    let letters: Vec<(usize, usize)> = if !jump_hit {
        Vec::new()
    } else if shaping.locating {
        crate::g2::file_search::run::run_in(name, &shaping.query)
            .into_iter()
            .collect()
    } else {
        crate::row::format::match_letters(name, &shaping.query)
    };
    let run = letters
        .first()
        .zip(letters.last())
        .map(|(first, last)| (first.0, last.1));
    let rtl = filename::is_rtl(name);
    let elide_at = |cells: usize| match run {
        Some(run) => {
            let (label, (start, end)) = filename::elide_around(name, cells, run, rtl);
            (label, (start < end).then_some((start, end)))
        }
        None => (filename::middle_elide(name, cells, rtl), None),
    };
    let fit = |cells: usize| {
        row::fitted_shaped(name, budget(cells), advance, elide_at, |text| {
            let label = filename::display_elided(name, text, rtl).0;
            let line = layout_line(&label, &shaping.font, shaping.body, window);
            (f32::from(line.width), line)
        })
    };
    let label = fit(plain_cells);
    let chevron = (row.dir() && budget(plain_cells) != budget(shaping.chevron_cells))
        .then(|| fit(shaping.chevron_cells))
        .filter(|text| text.0 != label.0);
    let width_sensitive = shaping.locating
        || label.0 != name
        || chevron.as_ref().is_some_and(|label| label.0 != name);
    let plain_label = label.0.clone().into_owned();
    let (plain, plain_match) = shape_name(label, name, &letters, rtl);
    let chevron = chevron.map(|label| shape_name(label, name, &letters, rtl));
    let (chevron, chevron_match) =
        chevron.map_or((None, None), |(glyphs, matched)| (Some(glyphs), matched));
    let size_label = match row {
        Row::Listing(facts) if shaping.size => Some(super::size_text(facts, walk, &shaping.words)),
        _ => None,
    };
    let size = size_label
        .as_ref()
        .map(|label| shape(label, &shaping.font, shaping.caption, window));
    Prepared {
        plain,
        location: (!location_label.is_empty()).then(|| {
            let path = filename::display_path(&location_label);
            shape(&path, &shaping.font, shaping.caption, window)
        }),
        label: plain_label,
        location_label,
        chevron,
        size,
        size_label: size_label.unwrap_or_default(),
        mark: row.mark(shaping.languages),
        dir: row.dir(),
        hidden: row.hidden(),
        matches: [plain_match, chevron_match],
        width_sensitive,
    }
}
