use super::*;
use crate::list::{
    bench::{bench_typeface, english, fixture, held, open, real_cx},
    columns::Cell,
};
use gpui::px;
use std::{cell::RefCell, rc::Rc};

/// The pre-reuse preparation path, including its separate measurement and drawing calls.
fn reference(
    facts: &RowFacts,
    extra: Extra,
    shaping: &Shaping,
    view: &ListView,
    layout: &Layout,
    blank: &Arc<LineLayout>,
    layout_line: impl Fn(&str, Pixels) -> Arc<LineLayout>,
) -> Prepared {
    let shape = |value: &str, size| GlyphRun::new(layout_line(value, size));
    let cell = |column: Column, value: &dyn Fn() -> String| {
        if layout.shown(column) {
            shape(
                &row::right_elide(&value(), shaping.cells[column.slot()]),
                shaping.caption,
            )
        } else {
            GlyphRun::new(Arc::clone(blank))
        }
    };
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
    let width = |value: &str| f32::from(shape(value, shaping.body).line().width);
    let (name, run, letters) =
        drawn_letters(&display, extra, &name_shaping, &view.query, Some(&width));
    let words = &view.words;
    let date = || {
        let full = view
            .date_stamp(facts)
            .map_or_else(|| "--".into(), |stamp| format::date_text(stamp, words));
        if view.picker.is_some() {
            full.split(' ').next().unwrap_or(&full).to_owned()
        } else {
            full
        }
    };
    let display = super::super::outline::display(&display);
    let (source, arrow) = row::decorate(row::shown_name(&display.name), display.link.as_deref());
    let projection = filename::Label::new(&source, arrow);
    let rtl = projection.rtl;
    let (drawn, indices) = projection.display(&name);
    Prepared {
        label: name.clone(),
        shaped_label: match &drawn {
            Cow::Owned(text) if run.is_some() => Some(text.clone()),
            _ => None,
        },
        rtl,
        size_text: format::size_text(facts, extra.walked, words),
        date_text: date(),
        created_text: if layout.shown(Column::Created) {
            facts
                .birth
                .map_or_else(|| "--".into(), |stamp| format::date_text(stamp, words))
        } else {
            String::new()
        },
        location: if location.is_empty() {
            GlyphRun::new(Arc::clone(blank))
        } else {
            shape(&filename::display_path(&location), shaping.caption)
        },
        name: shape(&drawn, shaping.body),
        link: None,
        size: cell(Column::Size, &|| {
            format::size_text(facts, extra.walked, words)
        }),
        date: cell(Column::Date, &date),
        created: cell(Column::Created, &|| {
            facts
                .birth
                .map_or_else(|| "--".into(), |stamp| format::date_text(stamp, words))
        }),
        mode: cell(Column::Mode, &|| {
            if view.place_recent.is_some() {
                row::left_elide(
                    &view.recent_location(&facts.name),
                    shaping.cells[Column::Mode.slot()],
                )
                .into_owned()
            } else {
                format::permissions(facts.mode)
            }
        }),
        // Row.kindText(): the reply's kinds[k], empty when the row names none.
        kind: cell(Column::Kind, &|| facts.kind.clone()),
        mark: Mark::for_facts(facts, shaping.languages),
        ink: row::name_ink(facts),
        run: run.map(|range| indices.span(range)),
        letters: letters
            .into_iter()
            .map(|range| indices.span(range))
            .collect(),
        washes: Vec::new(),
        bold: OnceCell::new(),
        width_sensitive: false,
        name_inset: 0,
    }
}

struct Case {
    name: &'static str,
    cells: usize,
    query: &'static str,
    searching: bool,
    picker: bool,
}

impl Case {
    const fn new(name: &'static str) -> Self {
        Self {
            name,
            cells: 28,
            query: "",
            searching: false,
            picker: false,
        }
    }
}

fn compare_line(actual: &GlyphRun, expected: &GlyphRun) {
    let (actual, expected) = (actual.line(), expected.line());
    assert_eq!(actual.font_size, expected.font_size);
    assert_eq!(actual.width, expected.width);
    assert_eq!(actual.ascent, expected.ascent);
    assert_eq!(actual.descent, expected.descent);
    assert_eq!(actual.len, expected.len);
    assert_eq!(actual.runs.len(), expected.runs.len());
    for (actual, expected) in actual.runs.iter().zip(&expected.runs) {
        assert_eq!(actual.font_id, expected.font_id);
        assert_eq!(actual.glyphs.len(), expected.glyphs.len());
        for (actual, expected) in actual.glyphs.iter().zip(&expected.glyphs) {
            assert_eq!(actual.id, expected.id);
            assert_eq!(actual.position, expected.position);
            assert_eq!(actual.index, expected.index);
            assert_eq!(actual.is_emoji, expected.is_emoji);
        }
    }
}

#[test]
fn preparation_preserves_the_original_labels_matches_and_shaped_glyphs() {
    let cases = [
        Case::new("letter.txt"),
        Case::new("an-unusually-long-financial-report-with-a-late-match.txt"),
        Case {
            cells: 9,
            ..Case::new("\u{8d44}\u{6599}\u{6587}\u{4ef6}\u{5224}\u{5b9a}.txt")
        },
        Case::new("file-cafe\u{301}-notes.txt"),
        Case::new("\u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629}-v2.txt"),
        Case {
            cells: 7,
            ..Case::new("developer-\u{1f469}\u{200d}\u{1f4bb}-pic.png")
        },
        Case {
            cells: 0,
            ..Case::new("unfittable.txt")
        },
        Case {
            query: "report",
            searching: true,
            ..Case::new("work/2026/expense-archive-report-final.pdf")
        },
        Case {
            picker: true,
            ..Case::new("a-long-picker-file-name-for-a-pdf-report.pdf")
        },
    ];
    let mut cx = real_cx();
    let window = open(&mut cx, held(Vec::new()), 760., 320.);
    window
        .update(&mut cx, |_, window, _| {
            let mut facts = fixture("uniform").swap_remove(0);
            facts.kind = "Portable document".into();
            let blank = Arc::new(LineLayout::default());
            let mut view = ListView {
                words: Rc::new(format::Words::from_catalog(&english())),
                ..ListView::default()
            };
            let mut layout = Layout {
                cells: [Some(Cell::default()); 5],
                ..Layout::default()
            };
            for (index, case) in cases.into_iter().enumerate() {
                facts.name = case.name.into();
                view.searching = case.searching;
                view.picker = case.picker.then_some(true);
                view.query = case.query.into();
                layout.cells[Column::Kind.slot()] = (!case.picker).then_some(Cell::default());
                let shaping = Shaping {
                    font: bench_typeface().font,
                    body: px(14.),
                    caption: px(12.),
                    name_cells: case.cells,
                    clip_cells: case.cells.saturating_sub(2),
                    advance: 8.43,
                    cells: [7, 10, 20, 20, 8],
                    ..Shaping::default()
                };
                let extra = Extra {
                    clipped: case.searching,
                    drop: case.searching.then_some(10),
                    ..Extra::default()
                };
                let layout_line = |value: &str, size| {
                    window.text_system().layout_line(
                        value,
                        size,
                        &[run_of(value.len(), &shaping.font)],
                        None,
                    )
                };
                let old_calls = RefCell::new(Vec::new());
                let expected = reference(
                    &facts,
                    extra,
                    &shaping,
                    &view,
                    &layout,
                    &blank,
                    |value, size| {
                        if size == shaping.body {
                            old_calls.borrow_mut().push(value.to_owned());
                        }
                        layout_line(value, size)
                    },
                );
                let new_calls = RefCell::new(Vec::new());
                let actual = prepare_with(
                    &facts,
                    extra,
                    &PrepareEnv {
                        shaping: &shaping,
                        view: &view,
                        layout: &layout,
                        blank: &blank,
                    },
                    |value, size| {
                        if size == shaping.body {
                            new_calls.borrow_mut().push(value.to_owned());
                        }
                        layout_line(value, size)
                    },
                    &mut |value| layout_line(value, shaping.caption),
                );
                assert_eq!(actual.label, expected.label);
                assert_eq!(actual.size_text, expected.size_text);
                assert_eq!(actual.date_text, expected.date_text);
                assert_eq!(actual.run, expected.run);
                assert_eq!(actual.letters, expected.letters);
                assert_eq!(actual.ink, expected.ink);
                for (actual, expected) in [
                    (&actual.name, &expected.name),
                    (&actual.size, &expected.size),
                    (&actual.date, &expected.date),
                    (&actual.location, &expected.location),
                    (&actual.mode, &expected.mode),
                    (&actual.kind, &expected.kind),
                ] {
                    compare_line(actual, expected);
                }
                let old_calls = old_calls.into_inner();
                let new_calls = new_calls.into_inner();
                let source = row::shown_name(&facts.name);
                let source = if view.searching {
                    source.rsplit('/').next().unwrap_or(&source)
                } else {
                    &source
                };
                let drawn = filename::display_elided(source, &actual.label, actual.rtl).0;
                assert_eq!(
                    new_calls
                        .iter()
                        .filter(|value| value.as_str() == drawn.as_ref())
                        .count(),
                    1
                );
                if index == 0 {
                    assert_eq!(actual.label, case.name);
                    assert_eq!((old_calls.len(), new_calls.len()), (2, 1));
                } else if index == 1 {
                    assert!(actual.label.contains('\u{2026}'));
                    assert!(
                        old_calls
                            .iter()
                            .filter(|value| **value == actual.label)
                            .count()
                            >= 2
                    );
                    assert!(new_calls.len() < old_calls.len());
                }
            }
        })
        .unwrap();
}

#[test]
fn perf_list_grid_permissions_match_column_formatter() {
    for bits in 0..=0o777 {
        for mode in [bits, bits | 0o100000, bits | !0o777] {
            let ascii = format::permissions_ascii(mode);
            assert_eq!(ascii.as_slice(), format::permissions(mode).as_bytes());
            assert_eq!(
                ascii.as_slice(),
                crate::columns::sets::permissions(mode).as_bytes()
            );
        }
    }
}

#[test]
fn issue_719_list_and_picker_shape_the_same_elided_filename() {
    use crate::row::filename::{extension, tests::*};

    let mut cx = real_cx();
    let handle = open(&mut cx, held(Vec::new()), 760., 320.);
    handle
        .update(&mut cx, |_, window, _| {
            let mut view = ListView::default();
            let layout = Layout::default();
            let blank = Arc::new(LineLayout::default());
            let shaping = Shaping {
                font: bench_typeface().font,
                body: px(14.),
                caption: px(12.),
                name_cells: 12,
                advance: 8.43,
                ..Shaping::default()
            };
            for name in REPROS {
                let facts = RowFacts {
                    name: name.into(),
                    ..RowFacts::default()
                };
                for picker in [None, Some(true)] {
                    view.picker = picker;
                    let env = PrepareEnv {
                        shaping: &shaping,
                        view: &view,
                        layout: &layout,
                        blank: &blank,
                    };
                    let label = prepare_cached(
                        &facts,
                        Extra::default(),
                        &env,
                        &mut CaptionCache::default(),
                        window,
                    );
                    assert_extension(label.name.line(), &label.label, extension(name).unwrap());
                }
            }
        })
        .unwrap();
}

#[path = "row_text_rtl_tests.rs"]
mod rtl;
