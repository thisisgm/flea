//! Undo and redo on the line alone: steps, bounds, selection and the chords that ask for them.
use super::super::{Entry, Kind};
use gpui::Modifiers;

fn entry(text: &str) -> Entry {
    let mut entry = Entry::default();
    entry.begin(text);
    entry
}

fn control(shift: bool) -> Modifiers {
    Modifiers {
        control: true,
        shift,
        ..Default::default()
    }
}

#[test]
fn redo_walks_back_through_every_undone_edit_with_its_selection() {
    let mut line = entry("caf\u{e9} \u{1f469}\u{200d}\u{1f4bb}.txt");
    let end = line.text.len();
    line.move_to(end);
    line.select_to(end - 4);
    assert!(line.reversed);
    line.replace(None, ".md");
    line.move_to(0);
    line.select_to(5);
    line.replace(None, "e\u{301}");
    let (first, second, third) = (
        "caf\u{e9} \u{1f469}\u{200d}\u{1f4bb}.txt",
        "caf\u{e9} \u{1f469}\u{200d}\u{1f4bb}.md",
        "e\u{301} \u{1f469}\u{200d}\u{1f4bb}.md",
    );
    assert_eq!(line.text, third);
    for _ in 0..2 {
        line.undo();
        assert_eq!((line.text.as_str(), line.selected.clone()), (second, 0..5));
        line.undo();
        assert_eq!(line.text, first);
        assert_eq!(line.selected, end - 4..end);
        assert!(line.reversed, "a backward selection comes back backward");
        assert!(!line.can_undo());
        line.undo();
        assert_eq!(line.text, first, "nothing is left to undo");
        line.redo();
        assert_eq!((line.text.as_str(), line.selected.clone()), (second, 0..5));
        line.redo();
        assert_eq!((line.text.as_str(), line.selected.clone()), (third, 3..3));
        assert!(!line.can_redo());
        line.redo();
        assert_eq!(line.text, third, "nothing is left to redo");
    }
}

#[test]
fn a_new_edit_or_session_drops_what_was_undone() {
    let undone = || {
        let mut line = entry("a");
        line.move_to(1);
        line.replace(None, "b");
        line.undo();
        assert!(line.can_redo());
        line
    };
    let mut line = undone();
    line.replace(None, "c");
    assert!(!line.can_redo());
    let mut line = undone();
    line.replace_and_mark(None, "\u{306b}", None);
    assert!(!line.can_redo());
    let mut line = undone();
    line.begin("next");
    assert!(!line.can_undo() && !line.can_redo());
    let mut line = undone();
    line.close();
    assert!(!line.can_undo() && !line.can_redo());
    assert!(line.start("/d"));
    assert!(!line.can_undo() && !line.can_redo());
    // A caret move is no edit.
    let mut line = undone();
    line.move_to(0);
    line.redo();
    assert_eq!(line.text, "ab");
}

#[test]
fn both_directions_share_one_bound() {
    let mut line = entry("");
    for _ in 0..80 {
        line.replace(None, "x");
    }
    for _ in 0..80 {
        line.undo();
    }
    assert_eq!(line.text.len(), 16, "64 steps are kept");
    for _ in 0..80 {
        line.redo();
    }
    assert_eq!(line.text.len(), 80);
    assert_eq!(line.history.undo.len(), 64);
}

#[test]
fn a_password_keeps_no_history_and_a_composition_holds_it() {
    let mut private = Entry {
        kind: Kind::Private,
        ..Entry::default()
    };
    private.begin("secret");
    private.replace(None, "changed");
    assert!(!private.can_undo() && !private.can_redo());
    assert!(!private.undo_key("z", control(false)));
    assert_eq!(private.text, "changed");

    let mut line = entry("a");
    line.replace(None, "b");
    line.replace_and_mark(None, "\u{306b}", None);
    let text = line.text.clone();
    for (key, shift) in [("z", false), ("z", true), ("y", false)] {
        assert!(!line.undo_key(key, control(shift)));
    }
    line.undo();
    assert_eq!(line.text, text, "a live composition is never undone");
    assert!(line.marked.is_some());
}

#[test]
fn the_chords_read_super_as_control_and_leave_every_other_key() {
    let platform = Modifiers {
        platform: true,
        ..Default::default()
    };
    for held in [control(false), platform] {
        let mut line = entry("a");
        line.replace(None, "b");
        assert!(line.undo_key("z", held));
        assert_eq!(line.text, "a");
        assert!(line.undo_key("y", held));
        assert_eq!(line.text, "b");
        assert!(line.undo_key("z", held));
        assert!(line.undo_key(
            "z",
            Modifiers {
                shift: true,
                ..held
            }
        ));
        assert_eq!(line.text, "b");
        assert!(!line.undo_key("x", held));
        assert!(!line.undo_key("z", Modifiers { alt: true, ..held }));
        assert!(!line.undo_key("z", Modifiers::default()));
    }
}

#[test]
fn a_completed_path_is_an_edit_of_its_own() {
    let mut line = entry("/d/al");
    line.move_to(5);
    line.replace(None, "x");
    line.undo();
    let super::super::Tab::Asked(ask) = line.complete("/", "/home/t", false) else {
        panic!("the first Tab asks for the folder");
    };
    let peeked = crate::path::Peeked {
        path: ask.dir,
        hidden: ask.hidden,
        failed: false,
        mode: 0,
        dirs: vec!["alpha".into()],
    };
    assert!(line.complete_with(&peeked, "/", "/home/t").is_some());
    assert_eq!(line.text, "/d/alpha/");
    assert!(!line.can_redo(), "the undone x belongs to the old line");
    line.undo();
    assert_eq!(line.text, "/d/al");
}

// The Wayland client's order for one batch: the marked text goes, then the commit, then the next preedit.
fn wayland(line: &mut Entry, commit: Option<&str>, preedit: Option<&str>) {
    if let Some(marked) = line.ime_marked() {
        assert!(line.ime_replace(Some(marked), ""));
    }
    if let Some(text) = commit {
        assert!(line.ime_replace(None, text));
    }
    if let Some(text) = preedit {
        assert!(line.ime_mark(None, text, None));
    }
}

const UPDATES: [&str; 4] = ["n", "\u{306b}", "\u{306b}h", "\u{306b}\u{307b}"];

fn compose(line: &mut Entry, commit: &str) {
    for preedit in UPDATES {
        wayland(line, None, Some(preedit));
    }
    wayland(line, Some(commit), None);
}

fn draft() -> Entry {
    let mut line = entry("draft.txt");
    line.move_to(0);
    line.select_to(5);
    line
}

#[test]
fn a_wayland_composition_is_one_step() {
    let mut line = draft();
    compose(&mut line, "\u{65e5}\u{672c}");
    assert_eq!(line.text, "\u{65e5}\u{672c}.txt");
    assert_eq!(line.history.undo.len(), 1);
    assert!(line.undo_key("z", control(false)));
    assert_eq!(
        (line.text.as_str(), line.selected.clone()),
        ("draft.txt", 0..5)
    );
    assert!(!line.can_undo());
    line.redo();
    assert_eq!(line.text, "\u{65e5}\u{672c}.txt");

    // Every committed composition is a step of its own, even when one batch commits and marks again.
    let mut line = draft();
    for _ in 0..10 {
        compose(&mut line, "\u{65e5}");
    }
    assert_eq!(line.history.undo.len(), 10);
    wayland(&mut line, None, Some("h"));
    wayland(&mut line, Some("\u{d55c}"), Some("g"));
    wayland(&mut line, Some("\u{ae00}"), None);
    assert_eq!(line.history.undo.len(), 12);
    for _ in 0..12 {
        line.undo();
    }
    assert_eq!(line.text, "draft.txt");
}

#[test]
fn a_cancelled_composition_leaves_at_most_one_step() {
    // At a caret the line is back as it was, so there is nothing to undo.
    let mut line = entry("draft.txt");
    line.move_to(5);
    line.replace(None, "s");
    for _ in 0..3 {
        for preedit in UPDATES {
            wayland(&mut line, None, Some(preedit));
        }
        wayland(&mut line, None, None);
    }
    // An empty preedit cancels as well.
    line.ime_mark(None, "n", None);
    line.ime_mark(None, "", None);
    assert_eq!(line.text, "drafts.txt");
    assert_eq!(line.history.undo.len(), 1);
    line.undo();
    assert_eq!(line.text, "draft.txt");

    // Over a selection the replaced text comes back in one step.
    let mut line = draft();
    for preedit in UPDATES {
        wayland(&mut line, None, Some(preedit));
    }
    wayland(&mut line, None, None);
    assert_eq!((line.text.as_str(), line.history.undo.len()), (".txt", 1));
    line.undo();
    assert_eq!(
        (line.text.as_str(), line.selected.clone()),
        ("draft.txt", 0..5)
    );
}

type Between = fn(&mut Entry);

#[test]
fn an_edit_after_a_cancelled_composition_is_a_step_of_its_own() {
    let plain = Modifiers::default();
    let between: [(&str, Between); 6] = [
        ("a key press", |line| assert!(!line.ime_key("x"))),
        ("a caret move", |line| line.move_to(0)),
        ("a selection", |line| line.select_to(0)),
        ("select all", |line| {
            line.select_all();
            line.move_to(0);
        }),
        ("an empty redo", |line| line.redo()),
        ("undo and redo", |line| {
            line.undo();
            line.redo();
        }),
    ];
    for (name, end) in between {
        let mut line = draft();
        wayland(&mut line, None, Some("n"));
        wayland(&mut line, None, None);
        end(&mut line);
        line.replace(None, "x");
        assert_eq!(
            (line.text.as_str(), line.history.undo.len()),
            ("x.txt", 2),
            "{name}"
        );
        line.undo();
        assert_eq!(line.text, ".txt", "{name}");
        line.undo();
        assert_eq!(line.text, "draft.txt", "{name}");
    }

    // Escape takes the composition itself; the word erase after it is an edit like any other.
    let mut line = entry("my draft.txt");
    line.move_to(3);
    line.select_to(8);
    wayland(&mut line, None, Some("n"));
    assert!(line.ime_key("escape"));
    assert!(line.control_erase("backspace", control(false)));
    assert_eq!((line.text.as_str(), line.history.undo.len()), (".txt", 2));
    assert!(!line.control_erase("backspace", plain));
    line.undo();
    assert_eq!(line.text, "my .txt");

    // A session that starts over keeps nothing of the composition before it.
    let mut line = draft();
    wayland(&mut line, None, Some("n"));
    wayland(&mut line, None, None);
    line.begin("next");
    line.replace(None, "x");
    line.undo();
    assert_eq!(line.text, "next");
}
