use super::*;
use crate::backend::{filter::fuzzyjump, listing::Listing};
use crate::jsondoc::parse;
use crate::tui::render::frame_tests::plain;
use crate::tui::{actions, theme::Theme, wire, wire::count};
use std::collections::BTreeSet;
use std::time::Duration;

const MATCHES: [usize; 4] = [3, 400, 40_000, 99_998];

// The backend's own code answers, so a rank here is the terminal's. Every row is a folder, so an open would leave this one.
struct Folder {
    names: Vec<String>,
    listing: Listing,
}
impl Folder {
    fn new(names: Vec<String>) -> Self {
        let mut listing = Listing::new();
        names.iter().for_each(|name| listing.push(name, false));
        Self { names, listing }
    }
    fn of(names: &[&str]) -> Self {
        Self::new(names.iter().map(|name| name.to_string()).collect())
    }
    // 100,000 names, four of them reports, all but the first far outside the window.
    fn large() -> Self {
        let mut names: Vec<String> = (0..100_000).map(|i| format!("{i:06}")).collect();
        for (row, name) in MATCHES.into_iter().zip(["a report", "b report", "report", "c report"]) {
            names[row] = name.into();
        }
        Self::new(names)
    }
    fn listed(&self, m: &mut Model, w: &mut Wire) {
        m.receive(parse(&format!(r#"{{"t":"listed","n":{}}}"#, self.names.len())).unwrap(), w).unwrap();
    }
    fn open(&self, w: &mut Wire) -> Model {
        let mut m = Model::new("/folder".into(), &Json::Null);
        m.height = 10;
        m.open(m.path.clone(), w).unwrap();
        self.listed(&mut m, w);
        self.serve(&mut m, w);
        m
    }
    // Answers every jump and window the terminal sent, and returns all it sent.
    fn serve(&self, m: &mut Model, w: &mut Wire) -> Vec<Json> {
        let mut all = Vec::new();
        loop {
            let sent = drain(w);
            if sent.is_empty() {
                return all;
            }
            for ask in &sent {
                match text(ask, "c") {
                    "fuzzyjump" => m.receive(self.answer(ask), w).unwrap(),
                    "window" => {
                        let start = count(ask, "start");
                        let rows: Vec<String> = self.names.iter().skip(start).take(count(ask, "count"))
                            .map(|name| format!(r#"{{"n":"{name}","d":true}}"#)).collect();
                        let line = format!(r#"{{"t":"rows","start":{start},"rows":[{}]}}"#, rows.join(","));
                        m.receive(parse(&line).unwrap(), w).unwrap();
                    }
                    _ => {}
                }
            }
            all.extend(sent);
        }
    }
    fn answer(&self, ask: &Json) -> Json {
        parse(&fuzzyjump::answer(&self.listing, text(ask, "query"), count(ask, "id"))).unwrap()
    }
}
fn drain(w: &mut Wire) -> Vec<Json> {
    w.send(vec![("c", word("fence"))]).unwrap();
    let mut sent = Vec::new();
    loop {
        let value = w.events.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        if text(&value, "c") == "fence" {
            return sent;
        }
        sent.push(value);
    }
}
fn press(m: &mut Model, w: &mut Wire, key: Key) {
    actions::key(m, &key, &Map::load(), w).unwrap();
}
fn named(m: &mut Model, w: &mut Wire, name: &str) {
    press(m, w, Key::named(name, ""));
}
fn typed(m: &mut Model, w: &mut Wire, keys: &str) {
    keys.chars().for_each(|c| press(m, w, Key::character(c, "")));
}
fn commands(sent: &[Json]) -> Vec<&str> {
    sent.iter().map(|value| text(value, "c")).collect()
}
fn editing(m: &Model) -> Option<&'static str> {
    m.editor.as_ref().map(|editor| editor.kind)
}
fn footer(m: &Model) -> String {
    plain(&crate::tui::prompts::status(m, &Theme::from_text(""), 128, Duration::ZERO).0)
}
// The large folder with "report" typed, answered and kept with Enter, the cursor on its best match.
fn stood(folder: &Folder, w: &mut Wire) -> Model {
    let mut m = folder.open(w);
    typed(&mut m, w, ";report");
    folder.serve(&mut m, w);
    named(&mut m, w, "Return");
    m
}

#[test]
fn typing_lands_on_the_best_match_off_screen_and_fetches_only_its_window() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = folder.open(&mut w);
    typed(&mut m, &mut w, ";report");
    assert_eq!(m.cursor, 0, "the cursor waits for the answer");
    assert!(m.fuzzy_jump.matches(3) && !m.fuzzy_jump.matches(400), "the held rows light up before it");
    let sent = folder.serve(&mut m, &mut w);
    assert_eq!(commands(&sent).iter().filter(|c| **c == "fuzzyjump").count(), 6, "one request per letter");
    // Four rows hold the query; row 40,000 is the query, so it outranks the earlier names.
    assert_eq!((m.cursor, &m.fuzzy_jump.rows[..]), (40_000, &MATCHES[..]));
    assert!(m.top <= m.cursor && m.cursor < m.top + m.height, "the cursor is on screen");
    assert_eq!(m.rows[&40_000].name, "report");
    let asked: usize = sent.iter().filter(|v| text(v, "c") == "window").map(|v| count(v, "count")).sum();
    assert!(asked <= 6 * m.height && m.rows.len() <= 6 * m.height, "{asked} rows asked, {} held", m.rows.len());
    assert_eq!((m.total, m.visible().len()), (100_000, m.height), "every row stays in the listing");
    wire::finish(w, reader);
}

#[test]
fn a_close_spelling_lands_on_the_name_the_window_would_pick() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::of(&["archive", "random.txt", "README.md", "zebra"]);
    let mut m = folder.open(&mut w);
    for (query, row) in [("readme", 2), ("raedme", 2), ("random", 1), ("zeb", 3)] {
        typed(&mut m, &mut w, &format!(";{query}"));
        folder.serve(&mut m, &mut w);
        assert_eq!(m.cursor, row, "{query}");
        named(&mut m, &mut w, "Escape");
    }
    wire::finish(w, reader);
}

#[test]
fn marks_outlive_every_jump() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = folder.open(&mut w);
    m.selected = BTreeSet::from([0, 1, 7]);
    for (query, row) in [("report", 40_000), ("000500", 500), ("c report", 99_998)] {
        typed(&mut m, &mut w, &format!(";{query}"));
        folder.serve(&mut m, &mut w);
        named(&mut m, &mut w, "Return");
        typed(&mut m, &mut w, "nN");
        folder.serve(&mut m, &mut w);
        assert_eq!((m.cursor, &m.selected), (row, &BTreeSet::from([0, 1, 7])), "{query}");
        named(&mut m, &mut w, "Escape");
        assert_eq!(m.selected.len(), 3, "Escape drops the jump before the marks");
    }
    wire::finish(w, reader);
}

#[test]
fn n_and_shift_n_cycle_and_wrap_only_while_a_jump_stands() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = stood(&folder, &mut w);
    for (key, row) in [('n', 99_998), ('n', 3), ('n', 400), ('N', 3), ('N', 99_998), ('N', 40_000)] {
        typed(&mut m, &mut w, &key.to_string());
        folder.serve(&mut m, &mut w);
        assert_eq!((m.cursor, m.rows.contains_key(&row)), (row, true), "{key}");
        assert!(m.editor.is_none(), "{key} opens no line");
    }
    // Between matches the count reads 0 and each key takes the nearest match on its side.
    m.cursor = 500;
    assert_eq!(counter(&m), "0 / 4");
    typed(&mut m, &mut w, "n");
    assert_eq!((m.cursor, counter(&m)), (40_000, "3 / 4".to_string()));
    named(&mut m, &mut w, "Escape");
    typed(&mut m, &mut w, "N");
    assert_eq!(editing(&m), Some("mkdir"), "without a jump N is New folder again");
    wire::finish(w, reader);
}

#[test]
fn letters_go_to_the_query_and_arrows_cycle_while_typing() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::of(&["Nun", "one", "nnn", "two", "noon"]);
    let mut m = folder.open(&mut w);
    typed(&mut m, &mut w, ";n");
    folder.serve(&mut m, &mut w);
    typed(&mut m, &mut w, "N");
    assert_eq!((m.fuzzy_jump.query(), editing(&m)), ("nN", Some("jump")));
    named(&mut m, &mut w, "Backspace");
    folder.serve(&mut m, &mut w);
    assert_eq!(m.fuzzy_jump.rows, [0, 1, 2, 4]);
    m.cursor = 0;
    for (key, row) in [(Key::named("Down", ""), 1), (Key::character('n', "ctrl"), 2), (Key::named("Down", ""), 4),
        (Key::named("Down", ""), 0), (Key::named("Up", ""), 4), (Key::character('p', "ctrl"), 2)] {
        press(&mut m, &mut w, key.clone());
        assert_eq!((m.cursor, editing(&m), m.fuzzy_jump.query()), (row, Some("jump"), "n"), "{key:?}");
    }
    wire::finish(w, reader);
}

#[test]
fn enter_keeps_the_match_and_opens_nothing() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = folder.open(&mut w);
    typed(&mut m, &mut w, ";report");
    folder.serve(&mut m, &mut w);
    named(&mut m, &mut w, "Return");
    assert!(folder.serve(&mut m, &mut w).is_empty(), "Enter sends no request");
    assert!(standing(&m) && m.pending.is_none());
    assert_eq!((m.cursor, m.path.to_str()), (40_000, Some("/folder")));
    // Enter before the answer keeps the query too, and the late answer moves the cursor without opening its row.
    typed(&mut m, &mut w, ";s");
    named(&mut m, &mut w, "Backspace");
    m.cursor = 0;
    named(&mut m, &mut w, "Return");
    assert!(m.fuzzy_jump.holds());
    press(&mut m, &mut w, Key::named("Delete", ""));
    let sent = folder.serve(&mut m, &mut w);
    assert!(!commands(&sent).contains(&"trash"), "no action lands on the row the cursor is leaving");
    assert!(m.cursor == 40_000 && m.pending.is_none());
    // Reopened, the line starts from the kept query; emptied, Enter ends the jump.
    typed(&mut m, &mut w, ";");
    assert_eq!(m.editor.as_ref().map(|editor| editor.value.as_str()), Some("report"));
    press(&mut m, &mut w, Key::character('u', "ctrl"));
    named(&mut m, &mut w, "Return");
    assert!(m.editor.is_none() && !standing(&m) && m.fuzzy_jump.rows.is_empty());
    wire::finish(w, reader);
}

#[test]
fn escape_drops_the_jump_from_the_line_and_from_the_listing() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = folder.open(&mut w);
    typed(&mut m, &mut w, ";report");
    let late = folder.answer(drain(&mut w).last().unwrap());
    named(&mut m, &mut w, "Escape");
    m.receive(late, &mut w).unwrap();
    assert_eq!((m.cursor, m.fuzzy_jump.rows.len(), editing(&m)), (0, 0, None), "a late answer moves nothing");
    let mut m = stood(&folder, &mut w);
    named(&mut m, &mut w, "Escape");
    assert_eq!((m.cursor, m.fuzzy_jump.query(), counter(&m)), (40_000, "", String::new()));
    assert!(!m.fuzzy_jump.matches(40_000) && !m.quit, "the cursor stays and nothing else closes");
    wire::finish(w, reader);
}

#[test]
fn a_relist_asks_again_without_moving_and_another_folder_ends_the_jump() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = stood(&folder, &mut w);
    m.cursor = 3;
    let stale = m.fuzzy_jump.id;
    let smaller = Folder::of(&["alpha", "beta", "gamma", "delta", "my report"]);
    smaller.listed(&mut m, &mut w);
    assert!(m.fuzzy_jump.waiting && !m.fuzzy_jump.holds() && counter(&m).is_empty());
    m.receive(parse(&fuzzyjump::answer(&folder.listing, "report", stale)).unwrap(), &mut w).unwrap();
    assert!(m.fuzzy_jump.waiting, "an answer about the old numbering is dropped");
    smaller.serve(&mut m, &mut w);
    assert_eq!((m.cursor, &m.fuzzy_jump.rows[..]), (3, &[4][..]), "a refresh never moves the cursor");
    typed(&mut m, &mut w, "n");
    assert_eq!(m.cursor, 4);
    // Rows past the end, in an answer that names this very request, are never kept.
    ask(&mut m, &mut w).unwrap();
    m.fuzzy_jump.moves = true;
    let line = format!(r#"{{"t":"fuzzyjumped","id":{},"query":"report","n":9,"rows":[4,77],"best":1}}"#, m.fuzzy_jump.id);
    m.receive(parse(&line).unwrap(), &mut w).unwrap();
    assert_eq!((m.cursor, &m.fuzzy_jump.rows[..], m.fuzzy_jump.holds()), (4, &[4][..], false));
    for line_open in [false, true] {
        if line_open { typed(&mut m, &mut w, ";gam"); }
        smaller.serve(&mut m, &mut w);
        m.open("/other".into(), &mut w).unwrap();
        smaller.listed(&mut m, &mut w);
        assert!(m.fuzzy_jump.query().is_empty() && editing(&m).is_none(), "another folder ends the jump");
        assert!(!commands(&smaller.serve(&mut m, &mut w)).contains(&"fuzzyjump"));
        m.open("/folder".into(), &mut w).unwrap();
        smaller.listed(&mut m, &mut w);
    }
    wire::finish(w, reader);
}

#[test]
fn a_query_without_a_match_stays_unmoved_when_a_relist_brings_one() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::of(&["alpha", "beta"]);
    let mut m = folder.open(&mut w);
    m.cursor = 1;
    typed(&mut m, &mut w, ";zzzz");
    folder.serve(&mut m, &mut w);
    assert_eq!((m.cursor, counter(&m)), (1, "0 / 0".to_string()));
    named(&mut m, &mut w, "Down");
    named(&mut m, &mut w, "Return");
    typed(&mut m, &mut w, "nN");
    assert_eq!((m.cursor, m.editor.is_none()), (1, true));
    let grown = Folder::of(&["alpha", "beta", "zzzz"]);
    grown.listed(&mut m, &mut w);
    grown.serve(&mut m, &mut w);
    assert_eq!((m.cursor, counter(&m)), (1, "0 / 1".to_string()));
    wire::finish(w, reader);
}

#[test]
fn an_empty_folder_and_wide_names_answer_without_a_panic() {
    let (mut w, reader) = wire::echo_wire();
    let empty = Folder::of(&[]);
    let mut m = empty.open(&mut w);
    typed(&mut m, &mut w, ";a");
    empty.serve(&mut m, &mut w);
    named(&mut m, &mut w, "Down");
    named(&mut m, &mut w, "Return");
    typed(&mut m, &mut w, "nN");
    assert_eq!((m.cursor, counter(&m)), (0, "0 / 0".to_string()));
    let wide = Folder::of(&["alpha", "Überblick.txt", "写真 旅行.png", "e\u{301}te\u{301}"]);
    let mut m = wide.open(&mut w);
    for (query, row) in [("旅行", 2), ("über", 1), ("写真", 2)] {
        typed(&mut m, &mut w, &format!(";{query}"));
        wide.serve(&mut m, &mut w);
        assert_eq!(m.cursor, row, "{query}");
        assert!(footer(&m).contains(query), "{query}: {}", footer(&m));
        named(&mut m, &mut w, "Escape");
    }
    wire::finish(w, reader);
}

#[test]
fn filter_find_and_go_to_folder_keep_their_own_lines() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    for (key, line) in [("/", "filter"), ("f", "search")] {
        let mut m = stood(&folder, &mut w);
        typed(&mut m, &mut w, key);
        assert_eq!((editing(&m), m.fuzzy_jump.query()), (Some(line), ""), "{key}");
    }
    let mut m = stood(&folder, &mut w);
    typed(&mut m, &mut w, ":");
    assert!(editing(&m).is_some_and(|kind| kind != "jump") && m.fuzzy_jump.query() == "report");
    let small = Folder::of(&["alpha", "beta"]);
    let mut m = small.open(&mut w);
    m.apply_filter("beta".into(), &mut w).unwrap();
    m.name_filter.waiting = false;
    typed(&mut m, &mut w, ";");
    assert_eq!((m.filter.as_str(), editing(&m)), ("", Some("jump")), "a jump needs every row, so the filter clears");
    let mut m = small.open(&mut w);
    m.search = "beta".into();
    typed(&mut m, &mut w, ";");
    assert_eq!(editing(&m), None, "Find results take no jump");
    wire::finish(w, reader);
}

#[test]
fn both_keys_open_the_line_and_yazi_keeps_its_semicolon() {
    let (mut w, reader) = wire::echo_wire();
    let small = Folder::of(&["alpha", "beta"]);
    for preset in ["default", "vim", "mac", "windows", "yazi"] {
        for key in [Key::character(';', ""), Key::character('j', "ctrl")] {
            let mut m = small.open(&mut w);
            m.preset = preset.into();
            press(&mut m, &mut w, key.clone());
            let opens = preset != "yazi" || key.mods == "ctrl";
            assert_eq!(editing(&m), opens.then_some("jump"), "{preset} {key:?}");
        }
    }
    wire::finish(w, reader);
}

#[path = "fuzzy_jump_draw_tests.rs"]
mod draw;
#[path = "fuzzy_jump_guard_tests.rs"]
mod guard;
