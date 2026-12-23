use super::*;
use crate::list::{
    bench::{bench_typeface, held, open, real_cx},
    row_text::run_of,
};
use crate::row::filename::Label;
use flea::protocol::RowFacts;
use gpui::{px, AppContext};

#[test]
fn the_target_starts_at_the_arrow_or_at_the_letters_an_elision_kept() {
    let full = "a-long-name -> /srv/target";
    let arrow = "a-long-name".len();
    let link = Label::new(full, Some(arrow));
    assert_eq!(link.elide_with_target(40, None).2, Some(arrow));
    let (drawn, _, target) = link.elide_with_target(16, None);
    assert_eq!(drawn, "a-long-n\u{2026}/target");
    assert_eq!(target, Some("a-long-n\u{2026}".len()));
    let (drawn, _, target) = link.elide_with_target(18, Some((0, arrow)));
    assert_eq!(drawn, "a-long-name -> /s\u{2026}");
    assert_eq!(target, Some(arrow));
    let (drawn, _, target) = link.elide_with_target(12, Some((0, arrow)));
    assert_eq!(drawn, "a-long-name\u{2026}");
    assert_eq!(target, Some(arrow));
    let (drawn, _, target) = link.elide_with_target(9, Some((0, arrow)));
    assert_eq!(drawn, "a-long-n\u{2026}");
    assert_eq!(target, None);
    // An ellipsis strictly inside the name keeps the arrow offset in the tail.
    let long_name = "a-very-long-name -> /x";
    let long_arrow = "a-very-long-name".len();
    let (drawn, _, target) = Label::new(long_name, Some(long_arrow)).elide_with_target(18, None);
    assert!(drawn.contains(" -> /x"), "{drawn}");
    assert_eq!(target, drawn.find(" -> /x"));
    // A name that holds an arrow of its own still splits at the link's arrow.
    let twice = "a -> b -> c";
    assert_eq!(
        Label::new(twice, Some(6)).elide_with_target(40, None).2,
        Some(6)
    );
    // 1-cell and 2-cell truncation never return Some(0) or paint target ink on the filename.
    let tiny = "alpha -> /a";
    let tiny_link = Label::new(tiny, Some(5));
    for cells in [0, 1, 2] {
        for run in [None, Some((0, 5))] {
            let (_, _, target) = tiny_link.elide_with_target(cells, run);
            assert_eq!(target, None, "cells={cells} run={run:?}");
        }
    }
    let (drawn, _, target) = tiny_link.elide_with_target(3, None);
    assert_eq!(drawn, "a\u{2026}a");
    assert_eq!(target, Some("a\u{2026}".len()));
}

#[test]
fn rtl_hebrew_symlink_sharing_extension_paints_no_target_ink_when_target_vanishes() {
    let name = "\u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4}\u{5d5}\u{5d6}\u{5d7}\u{5d8}\u{5d9}\u{5db}\u{5dc}\u{5de}\u{5e0}\u{5e1}\u{5e2}\u{5e4}\u{5e6}\u{5e7}\u{5e8}\u{5e9}\u{5ea}_notes.txt";
    let full = format!("{name} -> /tmp/file.txt");
    let arrow = name.len();
    let link = Label::new(&full, Some(arrow));
    // Under narrow width, the target disappears and only the Hebrew filename (ending in .txt) remains.
    let (drawn, _, target) = link.elide_with_target(20, None);
    assert!(drawn.ends_with(".txt"), "{drawn}");
    assert_eq!(
        target, None,
        "dropped target must not paint .txt in target ink"
    );
    for cells in [0, 1, 2] {
        let (_, _, target) = link.elide_with_target(cells, None);
        assert_eq!(target, None, "cells={cells}");
    }
    // When width keeps the target, the boundary sits at the arrow.
    let (drawn, _, target) = link.elide_with_target(40, None);
    assert!(drawn.contains(" -> /"), "{drawn}");
    assert_eq!(target, Some(arrow));

    // End-to-end ListView preparation: narrow hides target (no link halves), wide keeps it.
    let row = RowFacts {
        name: name.into(),
        link: Some("/tmp/file.txt".into()),
        mode: 0o120777,
        ..Default::default()
    };
    for (width, expect_halves) in [(180., false), (900., true)] {
        let mut cx = real_cx();
        let handle = open(&mut cx, held(vec![row.clone()]), width, 200.);
        crate::list::bench::frame(&mut cx, handle, 0.);
        handle
            .update(&mut cx, |view, _, _| {
                let list = view.list.borrow();
                let prepared = list.visible[0].prepared.as_ref().unwrap();
                assert_eq!(
                    prepared.link.is_some(),
                    expect_halves,
                    "width={width} label={:?}",
                    prepared.label
                );
            })
            .unwrap();
    }
}

#[test]
fn both_halves_together_are_the_whole_line_in_place() {
    let mut cx = real_cx();
    let handle = open(&mut cx, held(Vec::new()), 400., 200.);
    cx.update_window(handle.into(), |_, window, _| {
        let label = "shell -> /usr/share";
        let font = bench_typeface().font;
        let line =
            window
                .text_system()
                .layout_line(label, px(14.), &[run_of(label.len(), &font)], None);
        let halves = split(&line, "shell".len());
        let glyphs = |line: &LineLayout| -> Vec<_> {
            line.runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.index, glyph.position)))
                .collect()
        };
        let [name, target] = [0, 1].map(|half| glyphs(halves[half].line()));
        assert!(name.iter().all(|(index, _)| *index < 5) && name.len() == 5);
        assert!(target.iter().all(|(index, _)| *index >= 5));
        assert_eq!([name, target].concat(), glyphs(&line));
        assert!(halves.iter().all(|half| half.line().width == line.width));
    })
    .unwrap();
}

#[test]
fn only_link_rows_carry_two_halves() {
    let mut cx = real_cx();
    let rows = [("plain", None), ("shell", Some("/usr/share"))].map(|(name, link)| RowFacts {
        name: name.into(),
        link: link.map(Into::into),
        ..Default::default()
    });
    let handle = open(&mut cx, held(rows.into()), 900., 200.);
    crate::list::bench::frame(&mut cx, handle, 0.);
    handle
        .update(&mut cx, |view, _, _| {
            let list = view.list.borrow();
            let halves = |at: usize| list.visible[at].prepared.as_ref().unwrap().link.is_some();
            assert_eq!([halves(0), halves(1)], [false, true]);
        })
        .unwrap();
}
