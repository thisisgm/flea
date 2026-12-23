use super::*;
use crate::list::{
    bench::{bench_typeface, held, open, real_cx},
    row_text::run_of,
};
use flea::protocol::RowFacts;
use gpui::{px, AppContext};

#[test]
fn the_target_starts_at_the_arrow_or_at_the_letters_an_elision_kept() {
    let full = "a-long-name -> /srv/target";
    let arrow = "a-long-name".len();
    for (drawn, expected) in [
        (full, Some(arrow)),
        ("a-long-name -> /s\u{2026}", Some(arrow)),
        ("a-long-name\u{2026}", Some(arrow)),
        ("a-l\u{2026}me -> /srv/target", Some("a-l\u{2026}me".len())),
        ("a-lon\u{2026}rv/target", Some("a-lon\u{2026}".len())),
        ("a-long-n\u{2026}", None),
        ("a-long-name", None),
    ] {
        assert_eq!(target_at(full, arrow, drawn), expected, "{drawn}");
    }
    // A name that holds an arrow of its own still splits at the link's arrow.
    let twice = "a -> b -> c";
    assert_eq!(target_at(twice, 6, twice), Some(6));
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
