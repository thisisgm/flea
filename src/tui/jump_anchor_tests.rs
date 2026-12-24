// Tab on a folder whose name is not UTF-8: the line shows its lossy text, and every later key still means that folder.
use super::*;
use flea::bytename::ExactText as _;
use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf};

// The raw folder beside both folders its text could be taken for, each with a child of its own.
struct Twins {
    d: TestDir,
    raw: PathBuf,
}

impl Twins {
    fn new(tag: &str) -> Self {
        let d = TestDir::new(tag);
        let raw = d.path().join(OsStr::from_bytes(b"raw-\xff"));
        std::fs::create_dir_all(raw.join("kid-exact/grand")).unwrap();
        d.dir("raw-/kid-ascii");
        d.dir("raw-\u{fffd}/kid-aaa");
        Self { d, raw }
    }

    fn shown(&self) -> String {
        format!("{}/raw-\u{fffd}", self.d.path().display())
    }

    // Go to with the raw folder saved, picked with Down and filled in with Tab.
    fn tabbed(&self, w: &mut Wire) -> Model {
        let mut m = Model::new(self.d.path().into(), &Json::Null);
        let id = count(&start_go_to(&mut m, w), "id");
        m.jump.recent_rx = None;
        let line = format!(
            r#"{{"t":"jumped","id":{id},"favourites":["{}"],"zoxide":[],"recent":[],"frecency":{{}}}}"#,
            crate::json::escape(&self.raw.exact_text())
        );
        m.receive(parse(&line).unwrap(), w).unwrap();
        type_line(&mut m, w, "raw");
        let at = m.jump.suggestions.iter().position(|row| row.target == self.raw).expect("the raw folder is listed");
        for _ in 0..=at {
            press(&mut m, w, Key::named("Down", ""));
        }
        press(&mut m, w, Key::named("Tab", ""));
        assert_eq!(typed(&m), format!("{}/", self.shown()));
        assert_eq!(m.jump.cursor, None, "the line changed, so no row is highlighted");
        m
    }
}

fn typed(m: &Model) -> &str {
    &m.editor.as_ref().unwrap().value
}

fn settle(m: &mut Model) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while m.completer.running() && Instant::now() < deadline {
        crate::tui::completion::land(m);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!m.completer.running(), "the folder read ends");
}

fn opens(m: &mut Model, w: &mut Wire, folder: &Path) {
    drain(w);
    press(m, w, Key::named("Return", ""));
    assert_eq!(m.pending.as_deref(), Some(folder));
    let sent = drain(w);
    let list = sent.iter().find(|value| text(value, "c") == "list").expect("Return opens the folder");
    assert_eq!(text(list, "path"), folder.exact_text());
    assert!(m.jump.anchor.is_none(), "a closed prompt keeps no folder");
}

#[test]
fn tab_then_return_opens_the_exact_folder() {
    let twins = Twins::new("tui-jump-anchor-return");
    let (mut w, reader) = echo_wire();
    let mut m = twins.tabbed(&mut w);
    opens(&mut m, &mut w, &twins.raw);
    // Deleting the slash Tab added leaves the same folder named, and its completion puts the slash back.
    let mut m = twins.tabbed(&mut w);
    press(&mut m, &mut w, Key::named("Backspace", ""));
    assert_eq!(typed(&m), twins.shown());
    assert_eq!(m.completion, format!("{}/", twins.shown()));
    opens(&mut m, &mut w, &twins.raw);
    finish(w, reader);
}

#[test]
fn a_child_typed_after_tab_completes_and_opens_inside_the_exact_folder() {
    let twins = Twins::new("tui-jump-anchor-child");
    let (mut w, reader) = echo_wire();
    let kid = twins.raw.join("kid-exact");
    let kid_text = format!("{}/kid-exact/", twins.shown());

    let mut m = twins.tabbed(&mut w);
    type_line(&mut m, &mut w, "kid");
    settle(&mut m);
    assert_eq!(m.completion, kid_text, "neither look-alike folder answers");
    assert_eq!(m.jump.suggestions.first().map(|row| row.target.clone()), Some(kid.clone()));
    press(&mut m, &mut w, Key::named("Tab", ""));
    assert_eq!(typed(&m), kid_text);
    settle(&mut m);
    assert_eq!(m.completion, format!("{kid_text}grand/"));
    opens(&mut m, &mut w, &kid);

    // The same child through its highlighted row; taking the child back leaves the exact parent.
    let mut m = twins.tabbed(&mut w);
    type_line(&mut m, &mut w, "kid");
    settle(&mut m);
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Tab", ""));
    assert_eq!(typed(&m), kid_text);
    for _ in 0.."kid-exact/".len() {
        press(&mut m, &mut w, Key::named("Backspace", ""));
    }
    opens(&mut m, &mut w, &twins.raw);

    let mut m = twins.tabbed(&mut w);
    type_line(&mut m, &mut w, "kid-exact");
    opens(&mut m, &mut w, &kid);
    finish(w, reader);
}

#[test]
fn a_saved_place_does_not_answer_for_the_exact_folder() {
    let twins = Twins::new("tui-jump-anchor-place");
    let (mut w, reader) = echo_wire();
    let mut m = twins.tabbed(&mut w);
    let place = format!("{}/kid-aaa", twins.shown());
    let settings = parse(&format!(r#"{{"places":{{"favourites":[{{"label":"Twin","path":"{place}"}}]}}}}"#)).unwrap();
    m.completer = crate::tui::completion::Completion::at(&settings, twins.d.path().into());
    type_line(&mut m, &mut w, "kid");
    settle(&mut m);
    assert_eq!(m.completion, format!("{}/kid-exact/", twins.shown()));
    finish(w, reader);
}

#[test]
fn an_edit_that_leaves_the_tabbed_folder_drops_it() {
    let twins = Twins::new("tui-jump-anchor-edit");
    let (mut w, reader) = echo_wire();
    let mut m = twins.tabbed(&mut w);
    assert!(m.jump.anchor.is_some());
    for _ in 0..2 {
        press(&mut m, &mut w, Key::named("Backspace", ""));
    }
    assert_eq!(typed(&m), format!("{}/raw-", twins.d.path().display()));
    assert!(m.jump.anchor.is_none());
    // The same text typed by hand names the folder it spells.
    type_line(&mut m, &mut w, "\u{fffd}/");
    assert!(m.jump.anchor.is_none());
    opens(&mut m, &mut w, &twins.d.path().join("raw-\u{fffd}"));

    let mut m = twins.tabbed(&mut w);
    press(&mut m, &mut w, Key::named("Backspace", ""));
    type_line(&mut m, &mut w, "x");
    assert!(m.jump.anchor.is_none(), "a longer name is another folder");
    press(&mut m, &mut w, Key::named("Escape", ""));

    let mut m = twins.tabbed(&mut w);
    press(&mut m, &mut w, Key::named("Escape", ""));
    assert!(m.jump.anchor.is_none());
    finish(w, reader);
}

#[test]
fn a_folder_its_text_already_names_needs_no_anchor() {
    let d = TestDir::new("tui-jump-anchor-plain");
    let plain = d.dir("project-one");
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    let _ = start_go_to(&mut m, &mut w);
    type_line(&mut m, &mut w, "project");
    settle(&mut m);
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Tab", ""));
    assert!(m.jump.anchor.is_none());
    opens(&mut m, &mut w, &plain);
    finish(w, reader);
}

#[test]
fn home_relative_places_are_suggested() {
    let d = TestDir::new("tui-jump-tilde");
    let projects = d.dir("Projects");
    let settings = parse(r#"{"places":{"favourites":[{"label":"P","path":"~/Projects"},{"label":"H","path":"~"}]}}"#).unwrap();
    let (mut w, reader) = echo_wire();
    let mut m = Model::new("/".into(), &settings);
    m.completer = crate::tui::completion::Completion::at(&settings, d.path().into());
    let ask = start_go_to(&mut m, &mut w);
    let home = d.path().to_string_lossy().into_owned();
    assert_eq!(strings(&ask, "favourites"), [projects.to_string_lossy().into_owned(), home]);
    answer(&mut m, &mut w, &ask, &d.join("no-such-zoxide").to_string_lossy());
    let places: Vec<&Path> = m.jump.suggestions.iter().filter(|row| row.source == Source::Places).map(|row| row.target.as_path()).collect();
    assert_eq!(places, [projects.as_path(), d.path()]);
    finish(w, reader);
}
