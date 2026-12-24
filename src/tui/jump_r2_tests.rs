use super::*;
use flea::bytename::ExactText as _;
use std::{os::unix::ffi::OsStrExt, sync::mpsc};

#[test]
fn down_then_a_directory_completion_keeps_the_highlighted_folder() {
    let d = TestDir::new("tui-jump-completion-keeps");
    let _local = d.dir("project-local");
    let alpha = d.dir("alpha/project-one");
    let fake = zoxide_double(&d, &[(100, &alpha)]);
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    answer(&mut m, &mut w, &ask, &fake);
    type_line(&mut m, &mut w, "project");
    press(&mut m, &mut w, Key::named("Down", ""));
    assert_eq!(m.jump.chosen().map(|suggestion| suggestion.target.clone()), Some(alpha.clone()));
    let deadline = Instant::now() + Duration::from_secs(3);
    while m.completion.is_empty() && Instant::now() < deadline {
        crate::tui::completion::land(&mut m);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(m.completion, "project-local/");
    let at = m.jump.cursor.expect("the highlighted folder stays highlighted");
    assert_eq!(m.jump.suggestions[at].target, alpha);
    press(&mut m, &mut w, Key::named("Return", ""));
    assert!(m.editor.is_none());
    assert_eq!(m.pending.as_deref(), Some(alpha.as_path()));
    finish(w, reader);
}

#[test]
fn down_then_the_whole_jumped_answer_keeps_the_highlighted_folder() {
    let d = TestDir::new("tui-jump-whole-keeps");
    let alpha = d.dir("alpha/project-one");
    let beta = d.dir("beta/project-two");
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    m.jump.whole_wait = true;
    let answer = |id: usize| {
        format!(
            r#"{{"t":"jumped","id":{id},"favourites":[],"zoxide":["{}","{}"],"recent":[],"frecency":{{}}}}"#,
            crate::json::escape(&alpha.to_string_lossy()),
            crate::json::escape(&beta.to_string_lossy())
        )
    };
    m.receive(parse(&answer(id)).unwrap(), &mut w).unwrap();
    let whole_id = m.jump.id;
    assert_ne!(whole_id, id, "the provisional answer asks for the whole one");
    type_line(&mut m, &mut w, "project");
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Down", ""));
    assert_eq!(m.jump.chosen().map(|suggestion| suggestion.target.clone()), Some(beta.clone()));
    m.receive(parse(&answer(whole_id)).unwrap(), &mut w).unwrap();
    assert_eq!(m.jump.chosen().map(|suggestion| suggestion.target.clone()), Some(beta.clone()));
    press(&mut m, &mut w, Key::named("Return", ""));
    assert_eq!(m.pending.as_deref(), Some(beta.as_path()));
    finish(w, reader);
}

#[test]
fn down_then_recent_history_landing_keeps_the_highlighted_folder() {
    let d = TestDir::new("tui-jump-history-keeps");
    let alpha = d.dir("alpha/project-one");
    let beta = d.dir("beta/project-two");
    let fake = zoxide_double(&d, &[(100, &alpha), (50, &beta)]);
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    answer(&mut m, &mut w, &ask, &fake);
    type_line(&mut m, &mut w, "project");
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Down", ""));
    assert_eq!(m.jump.chosen().map(|suggestion| suggestion.target.clone()), Some(beta.clone()));
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(vec![format!("{}/readme.txt", alpha.display())]);
    m.jump.recent_rx = Some(rx);
    super::super::poll(&mut m, &mut w).unwrap();
    assert_eq!(m.jump.chosen().map(|suggestion| suggestion.target.clone()), Some(beta.clone()));
    press(&mut m, &mut w, Key::named("Return", ""));
    assert_eq!(m.pending.as_deref(), Some(beta.as_path()));
    finish(w, reader);
}

#[test]
fn an_exact_leaf_beats_a_higher_frecency_typo_and_scattered_noise_is_dropped() {
    let (mut w, reader) = echo_wire();
    let mut m = Model::new("/fx/v/work".into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    m.jump.recent_rx = None;
    let rows = format!(
        r#"{{"t":"jumped","id":{id},"favourites":[],"zoxide":["/srv/flex","/srv/flea","/srv/zzzzfzzzlzzzezzzazzzz"],"recent":[],"frecency":{{"/srv/flex":100.0,"/srv/flea":1.0}}}}"#
    );
    m.receive(parse(&rows).unwrap(), &mut w).unwrap();
    type_line(&mut m, &mut w, "flea");
    let paths: Vec<&str> = m.jump.suggestions.iter().map(|suggestion| suggestion.path.as_str()).collect();
    let exact = paths.iter().position(|path| *path == "/srv/flea").expect("exact leaf is listed");
    let typo = paths.iter().position(|path| *path == "/srv/flex").expect("bounded typo is listed below it");
    assert!(exact < typo, "exact leaf outranks higher-frecency typo: {paths:?}");
    assert!(!paths.contains(&"/srv/zzzzfzzzlzzzezzzazzzz"), "scattered noise is dropped: {paths:?}");
    finish(w, reader);
}

#[test]
fn a_non_utf8_jumped_folder_displays_tabs_and_opens_the_raw_path() {
    let d = TestDir::new("tui-jump-raw");
    let raw = d.path().join(std::ffi::OsStr::from_bytes(b"raw-\xff"));
    std::fs::create_dir(&raw).unwrap();
    let encoded = raw.exact_text().into_owned();
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    m.jump.recent_rx = None;
    let line = format!(
        r#"{{"t":"jumped","id":{id},"favourites":["{}"],"zoxide":[],"recent":[],"frecency":{{}}}}"#,
        crate::json::escape(&encoded)
    );
    m.receive(parse(&line).unwrap(), &mut w).unwrap();
    type_line(&mut m, &mut w, "raw");
    let suggestion = m.jump.suggestions.first().expect("raw folder is suggested").clone();
    assert_eq!(suggestion.target, raw);
    assert!(!suggestion.display.contains('\0') && !suggestion.display.contains("7261772dff"));
    assert!(!suggestion.path.contains('\0') && !suggestion.path.contains("7261772dff"));
    let theme = Theme::from_text("");
    let shown = frame_tests::grid(&render::frame(&m, &theme, &Map::load(), 80, 12, Duration::ZERO), 80, 12).join("\n");
    assert!(!shown.contains('\0') && !shown.contains("7261772dff"));
    assert!(shown.contains("raw-"));
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Tab", ""));
    let value = m.editor.as_ref().unwrap().value.clone();
    assert!(!value.contains('\0') && !value.contains("7261772dff") && value.ends_with('/'));
    assert!(value.contains("raw-\u{fffd}"));
    press(&mut m, &mut w, Key::named("Escape", ""));

    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    m.jump.recent_rx = None;
    let line = format!(
        r#"{{"t":"jumped","id":{id},"favourites":["{}"],"zoxide":[],"recent":[],"frecency":{{}}}}"#,
        crate::json::escape(&encoded)
    );
    m.receive(parse(&line).unwrap(), &mut w).unwrap();
    type_line(&mut m, &mut w, "raw");
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Return", ""));
    assert_eq!(m.pending.as_deref(), Some(raw.as_path()));
    let sent = drain(&mut w);
    let list = sent.iter().find(|value| text(value, "c") == "list").expect("Enter opens the raw folder");
    assert_eq!(text(list, "path"), encoded);
    finish(w, reader);
}

#[test]
fn late_and_unopened_jumped_replies_are_ignored() {
    let line = r#"{"t":"jumped","id":0,"favourites":[],"zoxide":["/srv/a"],"recent":[],"frecency":{"/srv/a":1.0}}"#;
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    m.receive(parse(line).unwrap(), &mut w).unwrap();
    assert!(m.jump.entries.is_empty() && m.jump.suggestions.is_empty());
    m.editor = Some(Editor::new("path", String::new(), m.path.clone()));
    m.receive(parse(line).unwrap(), &mut w).unwrap();
    assert!(m.jump.entries.is_empty() && m.jump.suggestions.is_empty());
    m.editor = None;
    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    let early = format!(
        r#"{{"t":"jumped","id":{id},"favourites":[],"zoxide":["/srv/a"],"recent":[],"frecency":{{}}}}"#
    );
    m.receive(parse(&early).unwrap(), &mut w).unwrap();
    assert!(!m.jump.entries.is_empty());
    type_line(&mut m, &mut w, "srv");
    press(&mut m, &mut w, Key::named("Escape", ""));
    assert!(m.editor.is_none());
    assert!(m.jump.entries.is_empty() && m.jump.suggestions.is_empty() && m.jump.cursor.is_none());
    assert!(m.jump.recent_rx.is_none() && !m.jump.running() && !m.completer.running());
    m.receive(parse(&early).unwrap(), &mut w).unwrap();
    assert!(m.jump.entries.is_empty() && m.jump.suggestions.is_empty(), "late reply after close is dropped");
    finish(w, reader);
}

#[test]
fn suggestions_cap_near_half_the_body_and_keep_the_listing_visible_in_sixteen_colors() {
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    let ask = start_go_to(&mut m, &mut w);
    let id = count(&ask, "id");
    m.jump.recent_rx = None;
    let favourites: Vec<String> = (0..5).map(|i| format!("/srv/f/folder-a{i}")).collect();
    let zoxide: Vec<String> = (0..5).map(|i| format!("/srv/z/folder-b{i}")).collect();
    let recent: Vec<String> = (0..5).map(|i| format!("/srv/r/folder-c{i}")).collect();
    let list = |paths: &[String]| paths.iter().map(|path| format!("\"{}\"", crate::json::escape(path))).collect::<Vec<_>>().join(",");
    let line = format!(
        r#"{{"t":"jumped","id":{id},"favourites":[{}],"zoxide":[{}],"recent":[{}],"frecency":{{}}}}"#,
        list(&favourites), list(&zoxide), list(&recent)
    );
    m.receive(parse(&line).unwrap(), &mut w).unwrap();
    assert_eq!(m.jump.suggestions.len(), 15);
    press(&mut m, &mut w, Key::named("Down", ""));
    let dark = "foreground='#cacccc'\nbackground='#101315'\naccent='#7aa2f7'\n";
    let mut rows = vec![String::new(); 24];
    super::super::draw(&m, &Theme::with_depth(dark, Depth::Sixteen), 80, 24, &mut rows);
    let drawn: Vec<&String> = rows.iter().filter(|row| !row.is_empty()).collect();
    assert_eq!(drawn.len(), 9, "overlay caps at its rule and eight rows so the listing stays visible");
    assert!(drawn.iter().all(|row| !row.contains("▎")), "16-color selected edge matches listing rows");
    let mut color = vec![String::new(); 24];
    super::super::draw(&m, &Theme::with_depth(dark, Depth::Truecolor), 80, 24, &mut color);
    assert!(color.iter().any(|row| row.contains("▎")), "truecolor selected edge keeps the accent bar");
    for _ in 0..14 {
        press(&mut m, &mut w, Key::named("Down", ""));
    }
    let chosen = m.jump.chosen().expect("last suggestion is reachable by Down").display.clone();
    let mut scrolled = vec![String::new(); 24];
    super::super::draw(&m, &Theme::with_depth(dark, Depth::Sixteen), 80, 24, &mut scrolled);
    let plain: String = scrolled.iter().filter(|row| !row.is_empty()).map(|row| frame_tests::plain(row)).collect::<Vec<_>>().join("\n");
    assert!(plain.contains(&chosen), "scrolling brings the last row into view: {plain:?}");
    assert_eq!(scrolled.iter().filter(|row| !row.is_empty()).count(), 9);
    finish(w, reader);
}
