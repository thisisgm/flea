//! #881: Save As and New Folder take the word erases, undo and redo every text field answers.
use super::filename::Filename;
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use gpui::{Entity, EntityInputHandler, Modifiers, TestAppContext};

fn open(cx: &mut TestAppContext, name: &str, folder: bool) -> (Fixture, Entity<Filename>) {
    let request = format!(r#"{{"mode":"save","folder":"/d","name":"{name}"}}"#);
    let mut f = fixture(cx, &request, None);
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":1,"path":"/d"}"#.into()));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked_with_frame();
    if folder {
        let at = f.cx.debug_bounds("picker-new-folder").unwrap().center();
        f.cx.simulate_click(at, Modifiers::none());
        f.cx.run_until_parked();
    }
    let field = f
        .read(|picker| {
            if folder {
                picker.chrome.folder.clone()
            } else {
                picker.browse.filename.clone()
            }
        })
        .unwrap();
    f.cx.update(|window, cx| {
        let focus = field.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    f.cx.run_until_parked_with_frame();
    (f, field)
}

// The field's text, checked against what the dialog holds for it.
fn text(f: &mut Fixture, field: &Entity<Filename>) -> String {
    f.cx.run_until_parked();
    let (text, save) = f.cx.update(|_, cx| {
        let field = field.read(cx);
        let save = field.save.as_ref();
        let asked = save.map(|save| save.read(cx).field_ref().asked_name().to_owned());
        (field.text().to_owned(), asked)
    });
    if let Some(asked) = save {
        // An empty line answers with the name the request supplied.
        let expected = if text.is_empty() { "a.txt" } else { &text };
        assert_eq!(asked, expected, "the Save line follows the field");
        assert_eq!(f.read(|picker| picker.listing.save_name.clone()), text);
    }
    text
}

fn begin(f: &mut Fixture, field: &Entity<Filename>, name: &str) {
    f.cx.update(|_, cx| field.update(cx, |field, cx| field.set(name, cx)));
    f.update(|picker, cx| {
        if picker.chrome.folder.is_none() {
            picker.save_name_edited(name.to_owned(), cx);
        }
    });
    f.cx.run_until_parked();
}

fn word_erase(cx: &mut TestAppContext, folder: bool) {
    let (mut f, field) = open(cx, "a.txt", folder);
    for (name, keys, left) in [
        ("report-final.tar.gz", "end ctrl-backspace", "report-"),
        (
            "report-final.tar.gz",
            "end ctrl-backspace ctrl-backspace",
            "",
        ),
        ("report-final.tar.gz", "home ctrl-delete", "-final.tar.gz"),
        ("alpha beta", "home right right ctrl-delete", "al beta"),
        ("alpha beta", "end left left ctrl-backspace", "alpha ta"),
        // A selection goes alone, the word around it stays.
        (
            "alpha beta",
            "home right shift-right shift-right ctrl-backspace",
            "aha beta",
        ),
        (
            "alpha beta",
            "home right shift-right shift-right ctrl-delete",
            "aha beta",
        ),
        (
            "e\u{301}cole re\u{301}sume\u{301}",
            "end ctrl-backspace",
            "e\u{301}cole ",
        ),
        (
            "\u{1f469}\u{200d}\u{1f4bb} caf\u{e9}",
            "end ctrl-backspace",
            "\u{1f469}\u{200d}\u{1f4bb} ",
        ),
    ] {
        begin(&mut f, &field, name);
        f.cx.simulate_keystrokes(keys);
        assert_eq!(text(&mut f, &field), left, "{name}: {keys}");
        f.cx.simulate_keystrokes("ctrl-z");
        assert_ne!(text(&mut f, &field), left, "{name}: {keys} is undone");
    }
    // At either end there is nothing to take, so nothing is left to undo either.
    for keys in [
        "home ctrl-backspace",
        "end ctrl-delete",
        "home backspace",
        "end delete",
    ] {
        begin(&mut f, &field, "alpha beta");
        f.cx.simulate_keystrokes(keys);
        assert_eq!(text(&mut f, &field), "alpha beta", "{keys}");
        assert!(!f.cx.update(|_, cx| field.read(cx).entry.can_undo()));
    }
}

#[gpui::test]
fn the_save_name_erases_by_word(cx: &mut TestAppContext) {
    word_erase(cx, false);
}

#[gpui::test]
fn the_new_folder_name_erases_by_word(cx: &mut TestAppContext) {
    word_erase(cx, true);
}

fn undo_redo(cx: &mut TestAppContext, folder: bool) {
    for preset in ["default", "vim", "mac", "windows"] {
        let (mut f, field) = open(cx, "a.txt", folder);
        let settings = flea::jsondoc::parse(&format!(r#"{{"keys":"{preset}"}}"#)).unwrap();
        f.update(|picker, cx| picker.apply_settings(&settings, cx));
        begin(&mut f, &field, "draft.txt");
        let sent = f.listing.sent().len();
        f.cx.simulate_input("ab");
        assert_eq!(text(&mut f, &field), "ab.txt");
        for (keys, now) in [
            ("ctrl-z", "a.txt"),
            ("ctrl-z", "draft.txt"),
            ("ctrl-z", "draft.txt"),
            ("ctrl-shift-z", "a.txt"),
            ("ctrl-y", "ab.txt"),
            ("ctrl-y", "ab.txt"),
            ("super-z", "a.txt"),
            ("super-shift-z", "ab.txt"),
            ("ctrl-z ctrl-z", "draft.txt"),
        ] {
            f.cx.simulate_keystrokes(keys);
            assert_eq!(text(&mut f, &field), now, "{preset}: {keys}");
        }
        assert_eq!(
            f.cx.update(|_, cx| field.read(cx).entry.selected.clone()),
            0..5,
            "the replaced stem is selected again"
        );
        f.cx.simulate_input("new");
        f.cx.simulate_keystrokes("ctrl-y ctrl-shift-z");
        assert_eq!(text(&mut f, &field), "new.txt", "typing ends the redo");
        assert_eq!(f.listing.sent().len(), sent, "no chord reaches the files");
        assert!(f.written().is_none());
    }
}

#[gpui::test]
fn the_save_name_undoes_and_redoes(cx: &mut TestAppContext) {
    undo_redo(cx, false);
}

#[gpui::test]
fn the_new_folder_name_undoes_and_redoes(cx: &mut TestAppContext) {
    undo_redo(cx, true);
}

fn composing(cx: &mut TestAppContext, folder: bool) {
    let (mut f, field) = open(cx, "a.txt", folder);
    begin(&mut f, &field, "draft.txt");
    f.cx.simulate_input("x");
    f.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "\u{306b}\u{307b}", None, window, cx)
        })
    });
    for keys in [
        "ctrl-z",
        "ctrl-shift-z",
        "ctrl-y",
        "ctrl-backspace",
        "ctrl-delete",
    ] {
        f.cx.simulate_keystrokes(keys);
        let (now, marked) = f.cx.update(|_, cx| {
            let entry = &field.read(cx).entry;
            (entry.text.clone(), entry.marked.clone())
        });
        assert_eq!(now, "x\u{306b}\u{307b}.txt", "{keys}");
        assert_eq!(marked, Some(1..7), "{keys}: the composition stays live");
    }
}

#[gpui::test]
fn a_composition_in_the_save_name_holds_the_chords(cx: &mut TestAppContext) {
    composing(cx, false);
}

#[gpui::test]
fn a_composition_in_the_new_folder_name_holds_the_chords(cx: &mut TestAppContext) {
    composing(cx, true);
}

// Wayland's order for one input method batch: the marked text goes, then the commit, then the next preedit.
fn batch(f: &mut Fixture, field: &Entity<Filename>, commit: &str, preedit: &str) {
    f.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            if let Some(marked) = field.marked_text_range(window, cx) {
                field.replace_text_in_range(Some(marked), "", window, cx);
            }
            if !commit.is_empty() {
                field.replace_text_in_range(None, commit, window, cx);
            }
            if !preedit.is_empty() {
                field.replace_and_mark_text_in_range(None, preedit, None, window, cx);
            }
        })
    });
    f.cx.run_until_parked();
}

fn wayland_composition(cx: &mut TestAppContext, folder: bool) {
    let (mut f, field) = open(cx, "a.txt", folder);
    begin(&mut f, &field, "draft.txt");
    f.cx.run_until_parked_with_frame();
    let updates = ["n", "\u{306b}", "\u{306b}h", "\u{306b}\u{307b}"];
    for preedit in updates {
        batch(&mut f, &field, "", preedit);
    }
    batch(&mut f, &field, "\u{65e5}\u{672c}", "");
    assert_eq!(text(&mut f, &field), "\u{65e5}\u{672c}.txt");
    f.cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&mut f, &field), "draft.txt");
    let (selected, more) = f.cx.update(|_, cx| {
        let entry = &field.read(cx).entry;
        (entry.selected.clone(), entry.can_undo())
    });
    assert_eq!((selected, more), (0..5, false));
    // A cancelled composition ends with the next key, so what is typed then undoes alone.
    for preedit in updates {
        batch(&mut f, &field, "", preedit);
    }
    batch(&mut f, &field, "", "");
    f.cx.simulate_input("x");
    assert_eq!(text(&mut f, &field), "x.txt");
    for now in [".txt", "draft.txt"] {
        f.cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&mut f, &field), now);
    }
}

#[gpui::test]
fn one_undo_takes_back_a_wayland_composition_in_the_save_name(cx: &mut TestAppContext) {
    wayland_composition(cx, false);
}

#[gpui::test]
fn one_undo_takes_back_a_wayland_composition_in_the_new_folder_name(cx: &mut TestAppContext) {
    wayland_composition(cx, true);
}

#[gpui::test]
fn the_chooser_filter_moves_and_erases_by_word(cx: &mut TestAppContext) {
    let (mut f, _) = open(cx, "a.txt", false);
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.simulate_keystrokes("/");
    f.cx.simulate_input("alpha beta");
    f.cx.simulate_keystrokes("ctrl-left");
    assert_eq!(f.read(|picker| picker.find.entry.cursor()), 6);
    f.cx.simulate_keystrokes("ctrl-backspace");
    assert_eq!(f.read(|picker| picker.find.entry.text.clone()), "beta");
    assert_eq!(
        f.read(|picker| picker.find.owner.query().to_owned()),
        "beta"
    );
    f.cx.simulate_keystrokes("ctrl-delete");
    assert_eq!(f.read(|picker| picker.find.owner.query().to_owned()), "");
}
