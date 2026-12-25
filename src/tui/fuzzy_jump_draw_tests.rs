use super::*;
use crate::tui::render::frame_tests::model;

#[test]
fn the_footer_and_the_rows_show_the_jump() {
    let theme = Theme::from_text("");
    let (mut w, reader) = wire::echo_wire();
    let mut m = model();
    m.total = 9;
    m.preview_visible = false;
    let names: Vec<String> = m.rows.values().map(|row| row.name.clone()).collect();
    let folder = Folder::new(names);
    typed(&mut m, &mut w, ";");
    assert!(footer(&m).starts_with("Jump to"), "{}", footer(&m));
    typed(&mut m, &mut w, "o");
    assert!(!footer(&m).contains(" / "), "no count before the answer: {}", footer(&m));
    folder.serve(&mut m, &mut w);
    let at = position_of(&m.fuzzy_jump.rows, Some(m.cursor)).unwrap() + 1;
    let total = m.fuzzy_jump.rows.len();
    assert!(total > 2 && footer(&m).starts_with("Jump to o") && footer(&m).contains(&format!("{at} / {total}")), "{}", footer(&m));
    m.selected = BTreeSet::from([0]);
    named(&mut m, &mut w, "Return");
    let line = footer(&m);
    assert!(line.starts_with("1 of 9 selected") && line.contains("Jump to o") && line.contains(&format!("{at} / {total}")), "{line}");
    let draw = |m: &Model| crate::tui::render::frame(m, &theme, &Map::load(), 130, 31, Duration::ZERO);
    m.cursor = 0;
    let frame = draw(&m);
    for name in ["Docs", "notes.txt", "todo.md", "Empty"] {
        assert!(plain(&frame).contains(name), "{name} stays on screen");
    }
    let ink = theme.match_ink(false);
    let marked = |frame: &str| frame.contains(&format!("n{ink}o"));
    assert!(marked(&frame), "the matched letter of notes.txt is filled");
    named(&mut m, &mut w, "Escape");
    assert!(!marked(&draw(&m)) && !footer(&m).contains("Jump to"));
    wire::finish(w, reader);
}

#[test]
fn a_label_marks_whole_letters_and_never_the_ellipsis() {
    let marked = |full: &str, drawn: &str, query: &str| label(full, drawn, query, "[", "]");
    assert_eq!(marked("my report.txt", "my report.txt", "REPORT"), "my [report].txt");
    assert_eq!(marked("写真 旅行.png", "写真 旅行.png", "旅行"), "写真 [旅行].png");
    assert_eq!(marked("my report.txt", "my rep\u{2026}", "report"), "my [rep]\u{2026}");
    assert_eq!(marked("my report.txt", "my\u{2026}", "report"), "my\u{2026}");
    assert_eq!(marked("alpha", "alpha", "zzzz"), "alpha");
    let close = marked("README.md", "README.md", "raedme");
    assert!(close.contains('[') && close.replace(['[', ']'], "") == "README.md", "{close}");
}
