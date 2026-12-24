// Which folders Go to lists, how many rows each source gets, and which key keeps or drops the highlighted one.
use super::*;

fn feed(m: &mut Model, w: &mut Wire, id: usize, zoxide: &[&str]) {
    let rows: Vec<String> = zoxide.iter().map(|path| format!("\"{}\"", crate::json::escape(path))).collect();
    let scores: Vec<String> = rows.iter().enumerate().map(|(at, path)| format!("{path}:{}.0", 100 - at)).collect();
    let line = format!(
        r#"{{"t":"jumped","id":{id},"favourites":[],"zoxide":[{}],"recent":[],"frecency":{{{}}}}}"#,
        rows.join(","),
        scores.join(",")
    );
    m.receive(parse(&line).unwrap(), w).unwrap();
}

fn listed(m: &Model) -> Vec<&str> {
    m.jump.suggestions.iter().map(|suggestion| suggestion.path.as_str()).collect()
}

fn chosen(m: &Model) -> Option<&str> {
    m.jump.chosen().map(|suggestion| suggestion.path.as_str())
}

fn settle(m: &mut Model) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while m.completer.running() && Instant::now() < deadline {
        crate::tui::completion::land(m);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!m.completer.running(), "the folder read ends");
}

fn matches(query: &str, zoxide: &[&str]) -> Vec<String> {
    let d = TestDir::new("tui-jump-matches");
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    feed(&mut m, &mut w, count(&ask, "id"), zoxide);
    type_line(&mut m, &mut w, query);
    let rows = listed(&m).into_iter().map(str::to_owned).collect();
    finish(w, reader);
    rows
}

#[test]
fn five_matching_folders_fill_five_rows() {
    for (query, folders) in [
        ("flrel", ["/srv/flea-release", "/srv/flood-relay", "/srv/fly-relics", "/srv/flea-release/docs", "/srv/flea-release/tools"]),
        ("project", ["/srv/p-roject-a", "/srv/p-roject-b", "/srv/p-roject-c", "/srv/projct-d", "/srv/projct-e"]),
    ] {
        let mut rows = matches(query, &folders);
        rows.sort();
        let mut want = folders.map(str::to_owned);
        want.sort();
        assert_eq!(rows, want, "{query}");
    }
}

#[test]
fn a_folder_already_listed_as_the_local_completion_takes_no_row_from_its_source() {
    let d = TestDir::new("tui-jump-local-row");
    let local = d.dir("project-local").to_string_lossy().into_owned();
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    let others = ["/srv/project-a", "/srv/project-b", "/srv/project-c", "/srv/project-d", "/srv/project-e", "/srv/project-f"];
    let folders: Vec<&str> = std::iter::once(local.as_str()).chain(others).collect();
    feed(&mut m, &mut w, count(&ask, "id"), &folders);
    type_line(&mut m, &mut w, "project");
    settle(&mut m);
    let want: Vec<&str> = std::iter::once("project-local/").chain(others.into_iter().take(5)).collect();
    assert_eq!(listed(&m), want);
    finish(w, reader);
}

#[test]
fn a_close_match_without_edits_outranks_a_more_visited_typo() {
    // The typo wins on its own name, its single run and its visits, so only the edit count puts it second.
    assert_eq!(matches("flrel", &["/srv/flrex", "/srv/fl/rel"]), ["/srv/fl/rel", "/srv/flrex"]);
}

#[test]
fn a_caret_move_keeps_the_highlighted_folder_and_an_edit_drops_it() {
    let d = TestDir::new("tui-jump-caret");
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let ask = start_go_to(&mut m, &mut w);
    feed(&mut m, &mut w, count(&ask, "id"), &["/srv/a/project-one", "/srv/b/project-two"]);
    type_line(&mut m, &mut w, "projec");
    settle(&mut m);
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Down", ""));
    for key in ["Left", "Home", "End"] {
        press(&mut m, &mut w, Key::named(key, ""));
        assert_eq!(chosen(&m), Some("/srv/b/project-two"), "{key}");
    }
    type_line(&mut m, &mut w, "t");
    assert!(listed(&m).contains(&"/srv/b/project-two"), "the folder still matches");
    assert_eq!(m.jump.cursor, None, "an edit drops the highlight");
    finish(w, reader);
}

#[test]
fn a_caret_move_keeps_the_highlighted_local_completion_without_another_read() {
    let d = TestDir::new("tui-jump-caret-local");
    let local = d.dir("project-local");
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let _ = start_go_to(&mut m, &mut w);
    type_line(&mut m, &mut w, "project");
    settle(&mut m);
    press(&mut m, &mut w, Key::named("Down", ""));
    for key in ["Left", "Home", "End"] {
        press(&mut m, &mut w, Key::named(key, ""));
        assert!(!m.completer.running(), "{key} reads the folder again");
        assert_eq!(m.completion, "project-local/", "{key}");
        assert_eq!(chosen(&m), Some("project-local/"), "{key}");
    }
    press(&mut m, &mut w, Key::named("Return", ""));
    assert_eq!(m.pending.as_deref(), Some(local.as_path()));
    finish(w, reader);
}

#[test]
fn a_short_terminal_gives_suggestions_half_its_body() {
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    let ask = start_go_to(&mut m, &mut w);
    feed(&mut m, &mut w, count(&ask, "id"), &["/srv/a", "/srv/b", "/srv/c", "/srv/d", "/srv/e"]);
    assert_eq!(m.jump.suggestions.len(), 5);
    let drawn = |lines: usize| {
        let mut rows = vec![String::new(); lines];
        super::super::draw(&m, &Theme::from_text(""), 80, lines, &mut rows);
        rows.iter().filter(|row| !row.is_empty()).count()
    };
    assert_eq!([drawn(5), drawn(8), drawn(12)], [1, 2, 4]);
    finish(w, reader);
}

// A reply is refused by the closed prompt and by its old id, each on its own.
#[test]
fn a_reply_needs_an_open_prompt_and_the_id_of_that_open() {
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    let id = count(&start_go_to(&mut m, &mut w), "id");
    let editor = m.editor.take();
    feed(&mut m, &mut w, id, &["/srv/a"]);
    assert!(m.jump.entries.is_empty(), "no prompt is open");
    m.editor = editor;
    super::super::close(&mut m);
    feed(&mut m, &mut w, id, &["/srv/a"]);
    assert!(m.jump.entries.is_empty(), "the answer belongs to the closed prompt");
    finish(w, reader);
}
