//! Layer 4 `view-transition` gate for the terminal: no place, strip or card moves the header, the rules or the status row.
use crate::tui::{
    actions::act,
    editor::Editor,
    keymap::Map,
    layout::CHROME_ROWS,
    model::Model,
    render::{self, frame_tests},
    theme::Theme,
    wire::{echo_wire, Wire},
};
use std::time::Duration;

const SCREENS: [(usize, usize); 4] = [(12, 5), (40, 12), (80, 24), (160, 48)];
const LISTED: &str = r#"{"t":"trashbrowse","id":1,"op":"list","ok":true,"total":1,"start":0,"rows":[{"uri":"trash:///old.txt","original":"/fx/v/work/old.txt","size":13,"deleted":"2025-06-14T09:30:00","directory":false,"icon":"text-plain"}]}"#;

/// One stop of a walk: its name, whether a card may stand over the rules there, and how the keyboard reaches it.
type Stop = (&'static str, bool, fn(&mut Model, &mut Wire));

fn folder(m: &mut Model, _: &mut Wire) {
    m.editor = None;
    m.sheet = false;
}
fn trash(m: &mut Model, w: &mut Wire) {
    act(m, "openTrash", w).unwrap();
    m.receive(crate::jsondoc::parse(LISTED).unwrap(), w).unwrap();
}
fn search(m: &mut Model, w: &mut Wire) {
    act(m, "search", w).unwrap();
}
fn contents(m: &mut Model, w: &mut Wire) {
    act(m, "searchContents", w).unwrap();
}
fn filter(m: &mut Model, _: &mut Wire) {
    m.editor = Some(Editor::new("filter", "no".into(), m.path.clone()));
}
fn jump(m: &mut Model, w: &mut Wire) {
    m.editor = None;
    act(m, "jumpTo", w).unwrap();
}
fn path(m: &mut Model, w: &mut Wire) {
    act(m, "pathBar", w).unwrap();
}
fn places(m: &mut Model, w: &mut Wire) {
    act(m, "sidebar", w).unwrap();
}
fn sheet(m: &mut Model, _: &mut Wire) {
    m.sheet = true;
}

const WALKS: [&[Stop]; 5] = [
    &[("folder", false, folder), ("trash", false, trash)],
    &[("folder", false, folder), ("search", false, search), ("contents", false, contents), ("folder again", false, folder)],
    &[("folder", false, folder), ("filter", false, filter), ("jump", false, jump)],
    &[("folder", false, folder), ("path", true, path)],
    &[("folder", false, folder), ("key sheet", true, sheet), ("folder again", false, folder), ("places", true, places)],
];

fn rows(m: &Model, columns: usize, lines: usize) -> Vec<String> {
    let stream = render::frame(m, &Theme::from_text(""), &Map::load(), columns, lines, Duration::ZERO);
    frame_tests::grid(&stream, columns, lines)
}

fn is_rule(row: &str) -> bool {
    row.chars().all(|cell| matches!(cell, '\u{2500}' | '\u{252c}' | '\u{2534}' | '\u{253c}'))
}

#[test]
fn every_transition_keeps_the_header_the_rules_and_the_status_row() {
    for (columns, lines) in SCREENS {
        for preview in [true, false] {
            for tabs in [1, 3] {
                for walk in WALKS {
                    let (mut w, _reader) = echo_wire();
                    let mut m = frame_tests::model();
                    m.preview_visible = preview;
                    (m.columns, m.height) = (columns, lines - CHROME_ROWS);
                    crate::tui::layout::prepare(&mut m);
                    for _ in 1..tabs {
                        let tab = m.tabs[0].clone();
                        m.tabs.push(tab);
                    }
                    for (name, card, step) in walk {
                        step(&mut m, &mut w);
                        (m.columns, m.height) = (columns, lines - CHROME_ROWS);
                        let drawn = rows(&m, columns, lines);
                        let at = format!("{columns}x{lines} preview {preview} {tabs} tabs {name}\n{}", drawn.join("\n"));
                        assert_eq!(drawn.len(), lines, "{at}");
                        for row in &drawn {
                            assert_eq!(crate::tui::cells::text_width(row), columns, "{at}");
                        }
                        assert_eq!(m.height, lines - CHROME_ROWS, "{at}: the body's height");
                        if *card {
                            continue;
                        }
                        assert!(is_rule(&drawn[1]), "{at}: the rule under the header");
                        assert!(is_rule(&drawn[lines - 2]), "{at}: the rule over the status row");
                        assert!(!is_rule(&drawn[0]) && !is_rule(&drawn[lines - 1]), "{at}: header and status");
                        assert!(drawn[2..lines - 2].iter().all(|row| !is_rule(row)), "{at}: a rule moved into the body");
                    }
                }
            }
        }
    }
}
