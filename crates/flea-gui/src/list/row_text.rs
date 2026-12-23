//! Name elision and prepared text shared by the List Element's retained rows.
use super::{
    columns::{Column, Layout},
    ListView,
};
use crate::row::{
    self,
    cache::{CaptionCache, Extra, Prepared, Shaping},
    filename, format,
    marks::Mark,
};
use flea::protocol::RowFacts;
use gpui::{Font, GlyphRun, Hsla, LineLayout, Pixels, TextRun, Window};
use std::{borrow::Cow, cell::OnceCell, sync::Arc};

pub(super) fn run_of(len: usize, font: &Font) -> TextRun {
    TextRun {
        len,
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// The name as drawn: middle-elided, or elided around a match run kept whole, at the budget its shaped `width` fits in the cells' pixels when one is given.
pub fn drawn_name(
    facts: &RowFacts,
    extra: Extra,
    shaping: &Shaping,
    query: &str,
    width: Option<&dyn Fn(&str) -> f32>,
) -> (String, Option<(usize, usize)>) {
    let (drawn, run, _) = drawn_letters(facts, extra, shaping, query, width);
    (drawn, run)
}

/// A byte range in a drawn name: a match run, or one matched stretch inside it.
pub type Span = (usize, usize);

/// `drawn_name` with each matched stretch of its run in the drawn name, so a close match washes its letters and never the gaps.
pub fn drawn_letters(
    facts: &RowFacts,
    extra: Extra,
    shaping: &Shaping,
    query: &str,
    width: Option<&dyn Fn(&str) -> f32>,
) -> (String, Option<Span>, Vec<Span>) {
    let (label, run, letters, (), _) = fit_letters(
        facts,
        extra,
        shaping,
        query,
        |name, budget, projection, elide| {
            let shaped_width =
                width.map(|width| move |label: &str| width(&projection.display(label).0));
            let width = shaped_width
                .as_ref()
                .map(|width| width as &dyn Fn(&str) -> f32);
            let (label, run) = row::fitted(name, budget, shaping.advance, width, elide);
            (label, run, ())
        },
    );
    (label, run, letters)
}

type Elision<'a> = (Cow<'a, str>, (Option<Span>, Option<usize>));
type FittedLetters<S> = (String, Option<Span>, Vec<Span>, S, Projection);

struct Projection {
    rtl: bool,
    label: Option<String>,
    indices: filename::Indices,
    /// The byte in the shaped label where a link's target starts.
    target: Option<usize>,
}

fn fit_letters<S>(
    facts: &RowFacts,
    extra: Extra,
    shaping: &Shaping,
    query: &str,
    fit: impl for<'a> FnOnce(
        &'a str,
        usize,
        filename::Label<'a>,
        &dyn Fn(usize) -> Elision<'a>,
    ) -> (Cow<'a, str>, (Option<Span>, Option<usize>), S),
) -> FittedLetters<S> {
    let display = super::outline::display(facts);
    let budget = if extra.clipped {
        shaping.clip_cells
    } else {
        shaping.name_cells
    };
    let budget = extra.drop.map_or(budget, |drop| drop.min(budget));
    let shown = row::shown_name(&display.name);
    let letters = format::match_letters(&shown, query);
    let run = letters
        .first()
        .zip(letters.last())
        .map(|(first, last)| (first.0, last.1));
    let (name, arrow) = row::decorate(shown, display.link.as_deref());
    let projection = filename::Label::new(&name, arrow);
    let elide = |cells| {
        let (drawn, run, target) = projection.elide_with_target(cells, run);
        (drawn, (run, target))
    };
    let (drawn, (run, target), shaped) = fit(&name, budget, projection, &elide);
    let letters = run.map_or_else(Vec::new, |run| row::letters_drawn(&name, &letters, run));
    let mut projection_info = Projection {
        rtl: projection.rtl,
        label: None,
        indices: filename::Indices::default(),
        target: target.map(|at| projection.display(&drawn).1.span((at, at)).0),
    };
    if run.is_some() {
        let (label, indices) = projection.display(&drawn);
        if let Cow::Owned(label) = label {
            projection_info.label = Some(label);
            projection_info.indices = indices;
        }
    }
    (drawn.into_owned(), run, letters, shaped, projection_info)
}

pub(super) struct PrepareEnv<'a> {
    pub shaping: &'a Shaping,
    pub view: &'a ListView,
    pub layout: &'a Layout,
    pub blank: &'a Arc<LineLayout>,
}

/// Shapes only visible cells, reusing cached caption layouts across rows.
pub(super) fn prepare_cached(
    facts: &RowFacts,
    extra: Extra,
    env: &PrepareEnv<'_>,
    captions: &mut CaptionCache,
    window: &Window,
) -> Prepared {
    let text = window.text_system();
    let shape_body = |value: &str, size: Pixels| {
        text.layout_line(value, size, &[run_of(value.len(), &env.shaping.font)], None)
    };
    let mut shape_caption =
        |value: &str| captions.shape(value, || shape_body(value, env.shaping.caption));
    let mut prepared = prepare_with(facts, extra, env, shape_body, &mut shape_caption);
    if facts.depth > 0 && env.shaping.advance > 0. {
        let plain = (env.layout.name.width / env.shaping.advance)
            .floor()
            .max(0.) as usize;
        prepared.name_inset = plain.saturating_sub(env.shaping.name_cells);
    }
    prepared
}

fn prepare_with(
    facts: &RowFacts,
    extra: Extra,
    env: &PrepareEnv<'_>,
    shape: impl Fn(&str, Pixels) -> Arc<LineLayout>,
    shape_caption: &mut dyn FnMut(&str) -> Arc<LineLayout>,
) -> Prepared {
    let PrepareEnv {
        shaping,
        view,
        layout,
        blank,
    } = *env;
    let mut display = Cow::Borrowed(facts);
    let mut name_shaping = Cow::Borrowed(shaping);
    let location = if view.searching {
        display.to_mut().name = facts
            .name
            .rsplit('/')
            .next()
            .unwrap_or(&facts.name)
            .to_owned();
        let location = crate::g2::file_search::run::location(
            &facts.name,
            "",
            "",
            flea::ui_logic_file_search::Scope::Folder,
        );
        let location = row::right_elide(&location, shaping.name_cells / 2).into_owned();
        if !location.is_empty() {
            let reserved = location.chars().map(row::cells_of).sum::<usize>();
            let shaped = name_shaping.to_mut();
            shaped.name_cells = shaped.name_cells.saturating_sub(reserved + 1);
            shaped.clip_cells = shaped.name_cells;
        }
        location
    } else {
        if view.recent || view.place_recent.is_some() {
            display.to_mut().name = facts
                .name
                .rsplit('/')
                .next()
                .unwrap_or(&facts.name)
                .to_owned();
        }
        String::new()
    };
    let mut width_sensitive = view.searching;
    let (label, run, letters, name, projection) = fit_letters(
        &display,
        extra,
        &name_shaping,
        &view.query,
        |name, budget, projection, elide| {
            let fitted = row::fitted_shaped(name, budget, shaping.advance, elide, |value| {
                let drawn = projection.display(value).0;
                let line = shape(&drawn, shaping.body);
                (f32::from(line.width), line)
            });
            width_sensitive |= fitted.0 != name;
            fitted
        },
    );
    let words = &view.words;
    let size_text = format::size_text(facts, extra.walked, words);
    let mut date_text = view
        .date_stamp(facts)
        .map_or_else(|| "--".into(), |stamp| format::date_text(stamp, words));
    if view.picker.is_some() && !view.picker_modified_time {
        date_text.truncate(date_text.find(' ').unwrap_or(date_text.len()));
    }
    let created_text = if layout.shown(Column::Created) {
        facts
            .birth
            .map_or_else(|| "--".into(), |stamp| format::date_text(stamp, words))
    } else {
        String::new()
    };
    let location = if location.is_empty() {
        GlyphRun::new(Arc::clone(blank))
    } else {
        GlyphRun::new(shape_caption(&filename::display_path(&location)))
    };
    let mut cell = |column: Column, value: &str| {
        if layout.shown(column) {
            let elided = row::right_elide(value, shaping.cells[column.slot()]);
            GlyphRun::new(shape_caption(&elided))
        } else {
            GlyphRun::new(Arc::clone(blank))
        }
    };
    let size = cell(Column::Size, &size_text);
    let date = cell(Column::Date, &date_text);
    let created = cell(Column::Created, &created_text);
    let mode = if layout.shown(Column::Mode) {
        if view.place_recent.is_some() {
            let recent = view.recent_location(&facts.name);
            let value = row::left_elide(&recent, shaping.cells[Column::Mode.slot()]);
            cell(Column::Mode, &value)
        } else {
            let perms = format::permissions_ascii(facts.mode);
            let value = std::str::from_utf8(&perms).unwrap_or("---------");
            cell(Column::Mode, value)
        }
    } else {
        GlyphRun::new(Arc::clone(blank))
    };
    let Projection {
        rtl,
        label: shaped_label,
        indices,
        target,
    } = projection;
    let letters: Vec<_> = letters
        .into_iter()
        .map(|range| indices.span(range))
        .collect();
    let washes = filename::washes(&name, &letters, rtl || shaped_label.is_some());
    Prepared {
        label,
        shaped_label,
        rtl,
        size_text,
        date_text,
        created_text,
        location,
        link: target.map(|at| super::link_line::split(&name, at)),
        name: GlyphRun::new(name),
        size,
        date,
        created,
        mode,
        kind: cell(Column::Kind, &facts.kind),
        mark: Mark::for_facts(facts, shaping.languages),
        ink: row::name_ink(facts),
        run: run.map(|range| indices.span(range)),
        letters,
        washes,
        bold: OnceCell::new(),
        width_sensitive,
        name_inset: 0,
    }
}

/// The cursor row's name with its match run in bold, the board's cursor treatment for a marked name.
pub(super) fn bold_name(prepared: &Prepared, shaping: &Shaping, window: &Window) -> GlyphRun {
    let bold = Font {
        weight: gpui::FontWeight::BOLD,
        ..shaping.font.clone()
    };
    // Each matched stretch in bold and every letter between them plain, as the wash marks them at rest.
    let mut runs = Vec::with_capacity(prepared.letters.len() * 2 + 1);
    let mut at = 0;
    for &(start, end) in &prepared.letters {
        let start = start.max(at);
        if end <= start {
            continue;
        }
        if start > at {
            runs.push(run_of(start - at, &shaping.font));
        }
        runs.push(run_of(end - start, &bold));
        at = end;
    }
    let label = prepared.shaped_label.as_deref().unwrap_or(&prepared.label);
    if label.len() > at {
        runs.push(run_of(label.len() - at, &shaping.font));
    }
    GlyphRun::new(
        window
            .text_system()
            .layout_line(label, shaping.body, &runs, None),
    )
}

#[cfg(test)]
#[path = "row_text_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "row_text_picker_tests.rs"]
mod picker_tests;
