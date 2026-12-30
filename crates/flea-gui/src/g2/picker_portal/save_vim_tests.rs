//! #881: with the Vim key preset, Escape turns Save As's name to Normal mode and a second one cancels.
use super::filename::Filename;
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use super::text::EntryHost;
use gpui::Platform as _;
use gpui::{Entity, EntityInputHandler, Modifiers, TestAppContext};

fn open(cx: &mut TestAppContext, name: &str, preset: &str) -> (Fixture, Entity<Filename>) {
    let request = format!(r#"{{"mode":"save","folder":"/d","name":"{name}"}}"#);
    let mut f = fixture(cx, &request, None);
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":1,"path":"/d"}"#.into()));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"b.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}]}"#.into()));
    f.cx.run_until_parked();
    follow(&mut f, preset);
    let field = f.read(|picker| picker.browse.filename.clone()).unwrap();
    (f, field)
}

fn follow(f: &mut Fixture, preset: &str) {
    let settings = flea::jsondoc::parse(&format!(r#"{{"keys":"{preset}"}}"#)).unwrap();
    f.update(|picker, cx| picker.apply_settings(&settings, cx));
    f.cx.run_until_parked();
}

fn text(f: &mut Fixture, field: &Entity<Filename>) -> String {
    f.cx.run_until_parked();
    let (text, asked) = f.cx.update(|_, cx| {
        let field = field.read(cx);
        let save = field.save.as_ref().unwrap().read(cx);
        let asked = save.field_ref().asked_name().to_owned();
        (field.text().to_owned(), asked)
    });
    // An empty line answers with the name the request supplied.
    if !text.is_empty() {
        assert_eq!(asked, text, "the Save line follows the field");
    }
    text
}

// Normal mode's character, None while the field types.
fn caret(f: &mut Fixture, field: &Entity<Filename>) -> Option<std::ops::Range<usize>> {
    f.cx.run_until_parked();
    f.cx.update(|_, cx| field.read(cx).command_caret())
}

fn cancelled(f: &mut Fixture) -> bool {
    f.cx.run_until_parked();
    f.read(|picker| picker.answered())
}

// Each case opens the name in Insert mode with its stem selected, so the first Escape stands on the stem's last character.
fn check(cx: &mut TestAppContext, cases: &[(&str, &str, &str, Option<usize>)]) {
    let (mut f, field) = open(cx, "a.txt", "vim");
    for &(name, keys, after, at) in cases {
        f.cx.update(|_, cx| field.update(cx, |field, cx| field.set(name, cx)));
        f.cx.simulate_keystrokes("escape");
        f.cx.simulate_keystrokes(keys);
        assert_eq!(text(&mut f, &field), after, "{name}: {keys}");
        let start = caret(&mut f, &field).map(|caret| caret.start);
        assert_eq!(start, at, "{name}: {keys}");
        assert!(!cancelled(&mut f), "{name}: {keys}");
    }
}

#[gpui::test]
fn motions_stand_on_characters(cx: &mut TestAppContext) {
    let name = "report-final v2.txt";
    let mut cases = vec![];
    for (keys, at) in [
        ("0", 0),
        ("home", 0),
        ("$", 18),
        ("end", 18),
        ("$ l", 18),
        ("0 h", 0),
        ("0 l l", 2),
        ("0 right right left", 1),
        ("0 space backspace", 0),
        ("0 w", 6),
        ("0 w w", 7),
        ("0 w w w", 13),
        ("$ w", 18),
        ("0 e", 5),
        ("0 e e", 6),
        ("0 e e e", 11),
        ("0 e e e e", 14),
        ("$ e", 18),
        ("$ b", 16),
        ("$ b b", 15),
        ("$ b b b", 13),
        ("$ b b b b", 7),
        ("0 b", 0),
    ] {
        cases.push((name, keys, name, Some(at)));
    }
    cases.extend([
        ("  a.txt", "$ ^", "  a.txt", Some(2)),
        ("  a.txt", "$ 0", "  a.txt", Some(0)),
        // A cluster is one character: an accent and a joined emoji never split.
        ("e\u{301}a", "0 l", "e\u{301}a", Some(3)),
        (
            "\u{1f469}\u{200d}\u{1f4bb}a",
            "$ h",
            "\u{1f469}\u{200d}\u{1f4bb}a",
            Some(0),
        ),
    ]);
    check(cx, &cases);
}

#[gpui::test]
fn edits_and_operators_change_the_name(cx: &mut TestAppContext) {
    check(
        cx,
        &[
            ("draft.txt", "x", "draf.txt", Some(4)),
            ("draft.txt", "$ x", "draft.tx", Some(7)),
            ("draft.txt", "0 delete", "raft.txt", Some(0)),
            ("draft.txt", "X", "drat.txt", Some(3)),
            ("draft.txt", "0 X", "draft.txt", Some(0)),
            ("draft.txt", "0 l l D", "dr", Some(1)),
            ("draft.txt", "d d", "", Some(0)),
            ("draft.txt", "0 d w", ".txt", Some(0)),
            ("my draft.txt", "0 d w", "draft.txt", Some(0)),
            ("my draft.txt", "0 d e", " draft.txt", Some(0)),
            ("my draft.txt", "$ d w", "my draft.tx", Some(10)),
            ("draft.txt", "$ d b", "draft.t", Some(6)),
            ("draft.txt", "$ d 0", "t", Some(0)),
            ("draft.txt", "0 l d $", "d", Some(0)),
            ("e\u{301}a", "0 x", "a", Some(0)),
            // Changing leaves the field typing, so no command caret stands.
            ("draft.txt", "0 c w", ".txt", None),
            ("my draft.txt", "0 c w", " draft.txt", None),
            ("my draft.txt", "0 l l c w", "mydraft.txt", None),
            ("a b", "0 c w", " b", None),
            ("draft.txt", "0 c e", ".txt", None),
            ("draft.txt", "$ c b", "draft.t", None),
            // b has nowhere to go from the start, so its operator is dropped; h, 0 and ^ stay and change nothing.
            ("draft.txt", "0 c b", "draft.txt", Some(0)),
            ("draft.txt", "0 d b", "draft.txt", Some(0)),
            ("draft.txt", "0 c h", "draft.txt", None),
            ("draft.txt", "0 c 0", "draft.txt", None),
            ("draft.txt", "c c", "", None),
            ("draft.txt", "S", "", None),
            ("draft.txt", "s", "draf.txt", None),
            ("draft.txt", "0 l C", "d", None),
            // Ctrl+A picks the name for the next delete or change.
            ("draft.txt", "ctrl-a x", "", Some(0)),
            ("draft.txt", "ctrl-a c", "", None),
            // A key that is no motion, or Escape, drops the operator.
            ("draft.txt", "0 d z x", "raft.txt", Some(0)),
            ("draft.txt", "0 d escape x", "raft.txt", Some(0)),
            ("draft.txt", "0 d c w", "draft.txt", Some(5)),
        ],
    );
}

#[gpui::test]
fn inserting_starts_where_vim_starts_it(cx: &mut TestAppContext) {
    let (mut f, field) = open(cx, "draft.txt", "vim");
    f.cx.run_until_parked();
    f.cx.simulate_input("n");
    assert_eq!(
        text(&mut f, &field),
        "n.txt",
        "typing at once replaces the stem"
    );
    for (keys, after) in [
        ("i", "abZ-c"),
        ("a", "ab-Zc"),
        ("I", "Zab-c"),
        ("A", "ab-cZ"),
        ("s", "abZc"),
        ("S", "Z"),
    ] {
        f.cx.update(|_, cx| field.update(cx, |field, cx| field.set("ab-c", cx)));
        f.cx.simulate_keystrokes("escape 0 l l");
        f.cx.simulate_keystrokes(keys);
        assert_eq!(caret(&mut f, &field), None);
        f.cx.simulate_input("Z");
        assert_eq!(text(&mut f, &field), after, "{keys}");
    }
    for (name, after) in [("  ab", "  Zab"), ("   ", "   Z"), ("", "Z")] {
        f.cx.update(|_, cx| field.update(cx, |field, cx| field.set(name, cx)));
        f.cx.simulate_keystrokes("escape shift-i");
        f.cx.simulate_input("Z");
        assert_eq!(
            text(&mut f, &field),
            after,
            "I skips the blanks of {name:?}"
        );
    }
}

#[gpui::test]
fn u_and_ctrl_r_step_through_the_edits(cx: &mut TestAppContext) {
    let (mut f, field) = open(cx, "my draft.txt", "vim");
    f.cx.simulate_keystrokes("escape 0 d w x");
    assert_eq!(text(&mut f, &field), "raft.txt");
    for (keys, now) in [
        ("u", "draft.txt"),
        ("u", "my draft.txt"),
        ("u", "my draft.txt"),
        ("ctrl-r", "draft.txt"),
        ("ctrl-r", "raft.txt"),
        ("ctrl-r", "raft.txt"),
        ("ctrl-z", "draft.txt"),
    ] {
        f.cx.simulate_keystrokes(keys);
        assert_eq!(text(&mut f, &field), now, "{keys}");
        assert!(caret(&mut f, &field).is_some(), "{keys} stays in Normal");
    }
}

#[gpui::test]
fn normal_mode_types_nothing_and_offers_no_input_method(cx: &mut TestAppContext) {
    let (mut f, field) = open(cx, "draft.txt", "vim");
    f.cx.simulate_keystrokes("escape");
    f.cx.simulate_input("qzjk:/ ,HJ\u{e9}\u{65e5}");
    assert_eq!(text(&mut f, &field), "draft.txt");
    let path = f.update(|picker, cx| picker.browse.path_view(cx));
    assert!(!f.cx.update(|_, cx| path.read(cx).editing()));
    f.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "late", window, cx);
            field.replace_and_mark_text_in_range(None, "\u{306b}", None, window, cx);
            assert!(field.selected_text_range(false, window, cx).is_none());
        })
    });
    assert_eq!(text(&mut f, &field), "draft.txt");
    // The mode refuses text before the next frame drops the handler, and takes it again on Insert.
    f.cx.simulate_keystrokes("i escape");
    f.cx.simulate_input("A.bak");
    assert_eq!(text(&mut f, &field), "draft.txt.bak");
}

#[gpui::test]
fn escape_drops_a_composition_then_the_mode_then_the_dialog(cx: &mut TestAppContext) {
    let (mut f, field) = open(cx, "draft.txt", "vim");
    f.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "\u{306b}", None, window, cx)
        })
    });
    f.cx.simulate_keystrokes("escape");
    assert_eq!(text(&mut f, &field), ".txt");
    assert_eq!(caret(&mut f, &field), None, "the composition took this one");
    f.cx.simulate_keystrokes("escape");
    assert!(caret(&mut f, &field).is_some() && !cancelled(&mut f));
    f.cx.simulate_keystrokes("d escape");
    assert!(!cancelled(&mut f), "the operator took this one");
    f.cx.simulate_keystrokes("escape");
    assert!(cancelled(&mut f));
}

#[gpui::test]
fn dialog_keys_still_work_in_normal_mode(cx: &mut TestAppContext) {
    let (mut f, field) = open(cx, "draft.txt", "vim");
    f.cx.simulate_keystrokes("escape 0");
    f.cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        gpui::ClipboardItem::new_string("my ".into()),
    );
    f.cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text(&mut f, &field), "my draft.txt");
    // Leaving the field ends Normal mode.
    f.cx.simulate_keystrokes("tab");
    f.cx.run_until_parked();
    let focus = f.cx.update(|_, cx| field.read(cx).focus.clone());
    assert!(!f.cx.update(|window, _| focus.is_focused(window)));
    assert_eq!(caret(&mut f, &field), None);
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.simulate_keystrokes("escape");
    assert!(caret(&mut f, &field).is_some());
    // A name taken from a row opens in Insert mode with its stem selected.
    f.update(|picker, cx| picker.name_from_row(0, cx));
    f.cx.run_until_parked();
    assert_eq!(caret(&mut f, &field), None);
    f.cx.simulate_input("c");
    assert_eq!(text(&mut f, &field), "c.txt");
    f.cx.simulate_keystrokes("escape");
    // The first probe asked about an older name; its answer sends the one for c.txt, so Enter can ask for the review.
    for _ in 0..2 {
        let probe = f.checks.sent().last().unwrap().clone();
        let id = flea::json::field_usize(&probe, "id").unwrap();
        f.checks.say(Line::Reply(format!(r#"{{"t":"picker","id":{id},"op":"save","ok":true,"review":{id},"path":"/d/c.txt","collision":false}}"#)));
        f.cx.run_until_parked();
    }
    f.settle(|f| f.read(|picker| picker.accept_state().save_ready()));
    assert!(caret(&mut f, &field).is_some());
    f.cx.simulate_keystrokes("enter");
    assert!(f.checks.sent().last().unwrap().contains(r#""op":"review""#));
}

#[gpui::test]
fn only_the_vim_preset_and_only_the_save_name_have_modes(cx: &mut TestAppContext) {
    for preset in ["default", "mac", "windows"] {
        let (mut f, field) = open(cx, "draft.txt", preset);
        f.cx.simulate_input("dw");
        assert_eq!(text(&mut f, &field), "dw.txt");
        f.cx.simulate_keystrokes("escape");
        assert_eq!(caret(&mut f, &field), None);
        assert!(cancelled(&mut f), "{preset}: one Escape cancels");
    }
    let (mut f, field) = open(cx, "draft.txt", "vim");
    f.cx.simulate_keystrokes("escape");
    follow(&mut f, "default");
    assert_eq!(
        caret(&mut f, &field),
        None,
        "leaving the preset types again"
    );
    follow(&mut f, "vim");
    let at = f.cx.debug_bounds("picker-new-folder").unwrap().center();
    f.cx.simulate_click(at, Modifiers::none());
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.chrome.folder.is_some()));
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(
        f.read(|picker| picker.chrome.folder.is_none()),
        "New Folder closes on one Escape"
    );
    assert!(!cancelled(&mut f));
}

#[gpui::test]
fn the_footer_names_what_escape_does_in_each_mode(cx: &mut TestAppContext) {
    const SAVE: &str = "enter save \u{b7} esc cancel";
    const INSERT: &str = "enter save \u{b7} esc normal";
    let hint = |f: &mut Fixture| {
        f.cx.run_until_parked_with_frame();
        f.read(|picker| picker.hints().to_string())
    };
    for preset in ["default", "mac", "windows"] {
        let (mut f, _) = open(cx, "draft.txt", preset);
        assert_eq!(hint(&mut f), SAVE, "{preset}");
    }
    let (mut f, field) = open(cx, "draft.txt", "vim");
    assert_eq!(hint(&mut f), INSERT, "the dialog opens in Insert mode");
    for (keys, said) in [
        ("escape", SAVE),
        ("d", SAVE),
        ("escape", SAVE),
        ("i", INSERT),
        ("escape b", SAVE),
        ("c w", INSERT),
        ("tab", SAVE),
        ("shift-tab", INSERT),
    ] {
        f.cx.simulate_keystrokes(keys);
        assert_eq!(hint(&mut f), said, "{keys}");
    }
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    assert_eq!(hint(&mut f), SAVE, "the files hold the keyboard");
    // A standing listing filter stays behind Vim Insert: first Esc enters Normal, second clears it.
    f.cx.simulate_keystrokes("/ r e p enter");
    assert!(f.read(|picker| picker.find.holds_query()));
    let focus = f.cx.update(|_, cx| field.read(cx).focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    assert_eq!(hint(&mut f), INSERT, "Vim Insert beats standing filter");
    f.cx.simulate_keystrokes("escape");
    assert_eq!(caret(&mut f, &field), Some(0..1));
    assert!(f.read(|picker| picker.find.holds_query()));
    assert_eq!(
        hint(&mut f),
        f.read(|picker| picker.labels.hints_filtered.to_string())
    );
    f.cx.simulate_keystrokes("escape");
    assert!(!f.read(|picker| picker.find.holds_query()));
    assert_eq!(hint(&mut f), SAVE);
    f.cx.simulate_keystrokes("i");
    assert_eq!(hint(&mut f), INSERT);
    follow(&mut f, "default");
    assert_eq!(hint(&mut f), SAVE, "the preset is gone");
    follow(&mut f, "vim");
    assert_eq!(hint(&mut f), INSERT);
    let at = f.cx.debug_bounds("picker-new-folder").unwrap().center();
    f.cx.simulate_click(at, Modifiers::none());
    assert_eq!(hint(&mut f), "enter create \u{b7} esc close");
    f.cx.simulate_keystrokes("escape");
    assert_ne!(hint(&mut f), "enter create \u{b7} esc close");
    f.update(|picker, cx| picker.backend_failed(cx));
    assert_eq!(hint(&mut f), "esc cancel");
}
