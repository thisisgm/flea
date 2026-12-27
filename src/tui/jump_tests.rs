use super::*;
use crate::backend::testdir::TestDir;
use crate::jsondoc::{parse, Json};
use crate::tui::{
    action_key_tests::drain, actions, editor::Editor, input::Key, keymap::Map,
    render::{self, frame_tests}, theme::{Depth, Theme}, wire::{count, echo_wire, finish, text, Wire},
};
use std::path::Path;
use std::time::{Duration, Instant};

fn press(m: &mut Model, w: &mut Wire, key: Key) {
    actions::key(m, &key, &Map::load(), w).unwrap();
}

fn strings(value: &Json, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Json::as_array)
        .map(|rows| rows.iter().filter_map(Json::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn start_go_to(m: &mut Model, w: &mut Wire) -> Json {
    actions::act(m, "pathBar", w).unwrap();
    drain(w)
        .into_iter()
        .find(|value| text(value, "c") == "jump")
        .expect("Go to asks the backend for jump")
}

fn answer(m: &mut Model, w: &mut Wire, ask: &Json, zoxide: &str) {
    let id = count(ask, "id");
    let line = crate::backend::jump::answer_from(zoxide, id, 0, &strings(ask, "favourites"), &strings(ask, "recent"));
    m.receive(parse(&line).unwrap(), w).unwrap();
}

fn type_line(m: &mut Model, w: &mut Wire, line: &str) {
    for character in line.chars() {
        press(m, w, Key::character(character, ""));
    }
}

#[test]
fn go_to_folder_reads_new_favourites_when_opened() {
    let d = TestDir::new("tui-jump-updated-places");
    let store = crate::uistore::Store::at(&d.dir("state"), &d.dir("config"));
    let mut model = Model::new(d.path().into(), &store.read());
    let new_place = d.dir("deep/big-project");
    let settings = parse(&format!(r#"{{"places":{{"favourites":[{{"label":"Big project","path":"{}"}}]}}}}"#,
        crate::json::escape(new_place.to_str().unwrap()))).unwrap();
    store.update(&settings).unwrap();
    model.store = Some(store);
    let (mut wire, reader) = echo_wire();
    let ask = start_go_to(&mut model, &mut wire);
    assert_eq!(strings(&ask, "favourites"), [new_place.to_str().unwrap()]);
    finish(wire, reader);
}

// A zoxide double prints the folders exactly like the real binary, scored newest first.
fn zoxide_double(d: &TestDir, rows: &[(u32, &Path)]) -> String {
    let body: String = rows.iter().map(|(score, path)| format!("printf '{score} %s\\n' '{}'\n", path.display())).collect();
    d.script("zoxide", &format!("#!/bin/sh\n[ \"$*\" = 'query --list --all --score' ] || exit 9\n{body}")).to_string_lossy().into_owned()
}

#[test]
fn fake_zoxide_suggestions_step_with_arrows_and_enter_opens_the_pick() {
    let d = TestDir::new("tui-jump-zoxide");
    let alpha = d.dir("alpha/project-one");
    let beta = d.dir("beta/project-two");
    let fake = zoxide_double(&d, &[(100, &alpha), (50, &beta)]);
    let settings = parse(&format!(
        r#"{{"places":{{"favourites":[{{"label":"Alpha","path":"{}"}}]}}}}"#,
        crate::json::escape(&alpha.to_string_lossy())
    )).unwrap();
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &settings);
    let ask = start_go_to(&mut m, &mut w);
    assert_eq!(strings(&ask, "favourites"), [alpha.to_string_lossy().to_string()]);
    answer(&mut m, &mut w, &ask, &fake);
    type_line(&mut m, &mut w, "project");
    assert_eq!(
        m.jump.suggestions.iter().map(|suggestion| suggestion.path.clone()).collect::<Vec<_>>(),
        [alpha.to_string_lossy().to_string(), beta.to_string_lossy().to_string()]
    );
    let theme = Theme::from_text("");
    let frame = render::frame(&m, &theme, &Map::load(), 80, 12, Duration::ZERO);
    let rows = frame_tests::grid(&frame, 80, 12);
    assert!(rows.join("\n").contains("project-one") && rows.join("\n").contains("project-two"));
    press(&mut m, &mut w, Key::named("Down", ""));
    assert_eq!(m.jump.cursor, Some(0));
    press(&mut m, &mut w, Key::named("Down", ""));
    assert_eq!(m.jump.cursor, Some(1));
    press(&mut m, &mut w, Key::named("Up", ""));
    assert_eq!(m.jump.cursor, Some(0));
    press(&mut m, &mut w, Key::named("N", "ctrl"));
    assert_eq!(m.jump.cursor, Some(1));
    press(&mut m, &mut w, Key::named("P", "ctrl"));
    assert_eq!(m.jump.cursor, Some(0));
    press(&mut m, &mut w, Key::named("Return", ""));
    assert!(m.editor.is_none());
    assert_eq!(m.pending.as_deref(), Some(alpha.as_path()));
    let sent = drain(&mut w);
    let list = sent.iter().find(|value| text(value, "c") == "list").expect("Enter opens the highlighted folder");
    assert_eq!(text(list, "path"), alpha.to_string_lossy());
    finish(w, reader);
}

#[test]
fn tab_accepts_the_highlighted_suggestion_and_escape_leaves_the_folder() {
    let d = TestDir::new("tui-jump-tab");
    let alpha = d.dir("alpha/project-one");
    let fake = zoxide_double(&d, &[(100, &alpha)]);
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    answer(&mut m, &mut w, &ask, &fake);
    type_line(&mut m, &mut w, "project");
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Tab", ""));
    let expected = format!("{}/", alpha.to_string_lossy());
    assert_eq!(m.editor.as_ref().unwrap().value, expected);
    press(&mut m, &mut w, Key::named("Escape", ""));
    assert!(m.editor.is_none());
    assert_eq!(m.pending, None);
    assert_eq!(m.path.as_path(), d.path());
    assert!(m.jump.suggestions.is_empty() && m.completion.is_empty());
    finish(w, reader);
}

// Go to keeps local and Places completions when zoxide is absent, failing, slow or never answered.
#[test]
fn local_and_places_completions_survive_missing_failing_and_slow_zoxide() {
    let d = TestDir::new("tui-jump-fallback");
    let docs = d.dir("QqLocal");
    let places = d.dir("ZzzPlacesFolder");
    let settings = parse(&format!(
        r#"{{"places":{{"favourites":[{{"label":"ZzzPlaces","path":"{}"}}]}}}}"#,
        crate::json::escape(&places.to_string_lossy())
    )).unwrap();
    for script in [
        "exit 127".to_string(),
        "printf '100 /absent/dir\\n'; sleep 4".to_string(),
    ] {
        let slow = d.script("zoxide", &format!("#!/bin/sh\n{script}\n")).to_string_lossy().into_owned();
        let started = Instant::now();
        let line = crate::backend::jump::answer_from(&slow, 71, 0, &[], &[]);
        assert!(started.elapsed() < Duration::from_secs(4), "zoxide answer stayed bounded");
        let answer = parse(&line).unwrap();
        assert!(strings(&answer, "zoxide").is_empty(), "{line}");
    }
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &settings);
    let ask = start_go_to(&mut m, &mut w);
    answer(&mut m, &mut w, &ask, &d.join("no-such-zoxide").to_string_lossy());
    type_line(&mut m, &mut w, "Qq");
    let deadline = Instant::now() + Duration::from_secs(3);
    while m.completion.is_empty() && Instant::now() < deadline {
        crate::tui::completion::land(&mut m);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(m.completion, "QqLocal/");
    assert!(m.error.is_empty());
    assert!(m.jump.suggestions.iter().any(|suggestion| suggestion.path == "QqLocal/"));
    press(&mut m, &mut w, Key::named("Tab", ""));
    assert_eq!(m.editor.as_ref().unwrap().value, "QqLocal/");
    press(&mut m, &mut w, Key::named("Return", ""));
    assert_eq!(m.pending.as_deref(), Some(docs.as_path()));
    finish(w, reader);

    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &settings);
    let _ = start_go_to(&mut m, &mut w);
    type_line(&mut m, &mut w, "ZzzPlaces");
    let places_text = places.to_string_lossy().into_owned();
    assert_eq!(m.completion, places_text);
    assert!(m.jump.suggestions.iter().any(|suggestion| suggestion.path == places_text));
    finish(w, reader);
}

#[test]
fn narrow_short_and_themed_frames_keep_suggestion_rows_bounded() {
    let long = format!("/home/gm/{}/folder-{}", "very-long-segment".repeat(4), "x".repeat(40));
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    let line = format!(
        r#"{{"t":"jumped","id":{id},"favourites":[],"zoxide":["{long}","/srv/a/folder-two"],"recent":[],"frecency":{{"{long}":9.0}}}}"#
    );
    m.receive(parse(&line).unwrap(), &mut w).unwrap();
    m.editor = Some(Editor::new("path", "folder".into(), m.path.clone()));
    m.completion.clear();
    super::refresh(&mut m);
    let map = Map::load();
    let dark = "foreground='#cacccc'\nbackground='#101315'\naccent='#7aa2f7'\n";
    let light = "foreground='#111111'\nbackground='#ffffff'\naccent='#0a58ca'\n";
    for (columns, lines) in [(12, 5), (20, 6), (40, 8), (120, 30)] {
        for (depth, text) in [(Depth::Sixteen, dark), (Depth::Indexed, dark), (Depth::Truecolor, dark), (Depth::Truecolor, light)] {
            let theme = Theme::with_depth(text, depth);
            let mut rows = vec![String::new(); lines];
            super::draw(&m, &theme, columns, lines, &mut rows);
            for rendered in rows.iter().filter(|row| !row.is_empty()) {
                let plain = frame_tests::plain(rendered);
                assert_eq!(crate::tui::cells::text_width(&plain), columns, "{columns}x{lines} {depth:?}");
            }
            let frame = render::frame(&m, &theme, &map, columns, lines, Duration::ZERO);
            let grid = frame_tests::grid(&frame, columns, lines);
            assert_eq!(grid.len(), lines);
            assert!(grid.iter().all(|row| row.chars().count() == columns), "{columns}x{lines} {depth:?}");
        }
    }
    finish(w, reader);
}

#[path = "jump_r2_tests.rs"]
mod r2;
#[path = "jump_anchor_tests.rs"]
mod anchored;
#[path = "jump_pick_tests.rs"]
mod pick;
#[path = "jump_draw_tests.rs"]
mod drawn;
