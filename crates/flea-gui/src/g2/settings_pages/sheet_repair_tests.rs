//! Edits the sheet may not make, and rows it must not lose: a refused move, a composed character, a folder's own row.
use super::*;
use crate::window::user_keys::test_fixture::Sampler;
use flea::ui_logic_settings_pages::pages::UserKeyFacts;

#[path = "sheet_direction_tests.rs"]
mod direction;

impl Fixture {
    fn load(&mut self, text: &str) {
        fs::write(&self.path, text).unwrap();
        let cx = &mut self.open.cx;
        let update = self.open.handle.update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.user_keys.seen = Some(user::write::seen(&self.path).unwrap());
                shell.user_keys.facts.keys = user::parse(text);
                shell.user_keys_changed(window, cx);
            });
        });
        update.unwrap();
        draw(&mut self.open.cx);
    }

    // The sheet opened again over another keyboard, as a layout with other keys gives it.
    fn reopen(&mut self, sampler: Sampler) {
        let open = &mut self.open;
        let update = open.handle.update(&mut open.cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.user_keys.sample_keys = Some(sampler);
                shell.open_sheet(window, cx);
            });
            open.view = root.shell.read(cx).settings.sheet.clone().unwrap();
        });
        update.unwrap();
        draw(&mut open.cx);
    }

    // The sheet opened again under another preset, as Settings > Keys leaves it.
    fn preset(&mut self, name: &str) {
        let open = &mut self.open;
        let update = open.handle.update(&mut open.cx, |root, _, cx| {
            let data = flea::uistate::from_file(&format!("{{\"keys\":\"{name}\"}}"));
            root.shell
                .update(cx, |shell, _| shell.launch.settings.data = data);
        });
        update.unwrap();
        self.reopen(samples);
    }

    // Starts recording a key for `action` from the keyboard alone, in any language.
    fn record(&mut self, action: &str) {
        self.search("");
        self.open.view.update(&mut self.open.cx, |view, cx| {
            let rows = &view.sheet.ranked;
            view.sheet.cursor = rows.iter().position(|row| row.action == action).unwrap();
            view.sheet.browsed = true;
            cx.notify();
        });
        self.press("enter");
        assert!(self.shows("sheet-recording"), "recording {action}");
    }

    fn shows(&mut self, target: &'static str) -> bool {
        self.open.cx.debug_bounds(target).is_some()
    }

    // The keys the list draws for `action`, or None where it has no row.
    fn row_keys(&self, action: &str) -> Option<String> {
        self.open.view.read_with(&self.open.cx, |view, _| {
            let rows = &view.sheet.ranked;
            let index = rows.iter().position(|row| row.action == action)?;
            Some(view.sheet.result_keys(index).to_owned())
        })
    }

    fn key_down(&mut self, key: &str, typed: Option<&str>, composed: bool) {
        self.open.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: key.into(),
                key_char: typed.map(String::from),
                us_key: Some("q".into()),
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: composed,
        });
        draw(&mut self.open.cx);
    }
}

#[test]
fn keyboard_resets_only_the_selected_folder_then_confirms_reset_all() {
    let mut f = Fixture::new();
    let other = "[[code]]\nkey = \"F7\"\naction = \"goto\"\npath = \"/beta\" # keep\n";
    f.load(&format!(
        "[[code]]\nkey = \"F6\"\naction = \"goto\"\npath = \"/alpha\"\n{other}"
    ));
    // Each folder is a row of its own, so Reset on one names that folder alone.
    let (alpha, beta) = (user::goto_row("/alpha"), user::goto_row("/beta"));
    assert_eq!(f.row_keys(&alpha).as_deref(), Some("F6"));
    assert_eq!(f.row_keys(&beta).as_deref(), Some("F7"));
    f.press("ctrl-f a l p h a ctrl-r");
    assert_eq!(f.contents(), other);
    assert_eq!(f.binding("f6", 0), None);
    assert_eq!(f.binding("f7", 0), Some((beta, true)));
    // Reset all asks first; Escape leaves the file, Enter resets it.
    f.press("ctrl-shift-r");
    assert!(f.shows("sheet-confirm-reset"));
    assert_eq!(f.contents(), other);
    f.press("escape");
    assert_eq!(f.contents(), other);
    f.press("ctrl-shift-r enter");
    assert!(user::parse(&f.contents()).bindings.is_empty());
    assert_eq!(f.binding("f7", 0), None);
    // With nothing left to reset the two keys are no commands, and the search keeps typing.
    f.press("ctrl-shift-r");
    assert!(!f.shows("sheet-confirm-reset") && !f.shows("sheet-recording"));
}

#[test]
fn the_pointer_resets_one_folder_and_leaves_the_other() {
    let mut f = Fixture::new();
    let other = "[[code]]\nkey = \"F7\"\naction = \"goto\"\npath = \"/beta\"\n";
    f.load(&format!(
        "{other}[[code]]\nkey = \"F6\"\naction = \"goto\"\npath = \"/alpha\"\n"
    ));
    f.search("alpha");
    f.click("sheet-reset-goto /alpha");
    assert_eq!(f.contents(), other);
    assert!(f.binding("f7", 0).is_some());
}

#[test]
fn custom_f13_folder_is_searchable_and_resettable_without_a_cap() {
    let mut f = Fixture::new();
    f.load("[[code]]\nkey = \"F13\"\naction = \"goto\"\npath = \"/archive\"\n");
    f.click("sheet-filter-custom");
    for query in ["", "f13", "archive"] {
        f.search(query);
        f.open.view.read_with(&f.open.cx, |view, _| {
            assert_eq!(view.sheet.ranked.len(), 1, "{query}");
            assert_eq!(view.sheet.result_keys(0), "F13");
            assert!(view.sheet.custom_chord(&view.sheet.ranked[0].action, "F13"));
        });
    }
    f.press("ctrl-r");
    assert!(user::parse(&f.contents()).bindings.is_empty());
}

#[test]
fn a_plugin_action_bound_only_off_the_keyboard_has_a_row_to_find_and_reset() {
    let mut f = Fixture::new();
    let id = "example.checksums:sha256";
    let keys = user::parse(&format!("[[code]]\nkey = \"F13\"\naction = \"{id}\"\n"));
    assert_eq!(keys.bindings.len(), 1);
    f.open.view.update(&mut f.open.cx, |view, cx| {
        view.sheet.bindings.facts = UserKeyFacts {
            keys,
            plugins: vec![(id.into(), "SHA-256".into(), String::new())],
            resolved: Some(("default".into(), vec![user::Verdict::Live])),
            ..UserKeyFacts::default()
        };
        let board = view.sheet.keyboard.clone();
        view.sheet.set_keyboard(board);
        cx.notify();
    });
    f.click("sheet-filter-custom");
    for query in ["", "f13", "sha"] {
        f.search(query);
        f.open.view.read_with(&f.open.cx, |view, _| {
            let rows = &view.sheet.ranked;
            assert_eq!(rows.len(), 1, "{query}");
            assert_eq!(rows[0].action, id);
            assert_eq!(rows[0].label.resolve(&view.sheet.catalog), "SHA-256");
            assert_eq!(view.sheet.result_keys(0), "F13");
        });
    }
    assert!(f.shows("sheet-reset-example.checksums:sha256"));
}

#[test]
fn a_move_onto_a_letter_writes_the_character_and_runs_at_once() {
    let mut f = Fixture::new();
    f.press("ctrl-f s e t t i n g s enter alt-/");
    assert_eq!(f.binding("/", keys::ALT), Some(("settings".into(), true)));
    f.click("sheet-set-settings");
    f.press("g");
    // g runs cursorFirst, so the sheet asks before it moves anything.
    assert!(f.shows("sheet-replace"));
    assert!(f.contents().contains("[[alt]]"));
    f.press("enter");
    // The key alone would also take G under Caps Lock, where the preset runs cursorLast, and be refused whole. The
    // character g is one case: Settings moves onto it, and the dispatcher answers it on the next press.
    let text = f.contents();
    let file = user::parse(&text);
    assert_eq!(file.bindings.len(), 1, "{text}");
    let entry = &file.bindings[0];
    assert_eq!((entry.mods, entry.key.as_str()), ("text", "g"), "{text}");
    assert_eq!(f.binding("g", 0), Some(("settings".into(), true)));
    let last = Some(("cursorLast".into(), false));
    assert_eq!(f.binding("g", keys::SHIFT), last);
    assert_eq!(f.binding("/", keys::ALT), None);
}

#[test]
fn a_key_that_could_not_answer_is_refused_and_the_working_shortcut_stays() {
    let mut f = Fixture::new();
    f.press("ctrl-f s e t t i n g s enter alt-/");
    let before = f.contents();
    f.click("sheet-set-settings");
    // Home runs cursorFirst, and this keyboard has no Home: an entry for it would never answer. Once the sheet
    // offered the move anyway, dropped alt-/ and left Settings on no key at all.
    f.press("home");
    assert!(f.shows("sheet-recording") && !f.shows("sheet-replace"));
    assert_eq!(f.contents(), before);
    f.press("enter");
    assert!(!f.shows("sheet-recording"));
    assert_eq!(f.contents(), before);
    assert_eq!(f.binding("/", keys::ALT), Some(("settings".into(), true)));
}

#[test]
fn altgr_and_its_composed_character_never_replace_a_working_shortcut() {
    let mut f = Fixture::new();
    f.press("ctrl-f s e t t i n g s enter alt-/");
    let before = f.contents();
    f.click("sheet-set-settings");
    // AltGr alone is no chord, and the character it composes types: no table entry would ever run from it.
    f.key_down("alt_r", None, false);
    f.key_down("@", Some("@"), true);
    assert!(f.shows("sheet-recording"));
    assert_eq!(f.contents(), before);
    f.press("enter");
    assert!(!f.shows("sheet-recording"));
    assert_eq!(f.binding("/", keys::ALT), Some(("settings".into(), true)));
    // The modifier by any of its names leaves the recording waiting for the key that follows it.
    f.click("sheet-set-settings");
    for name in ["alt_r", "iso_level3_shift", "shift_l", "control"] {
        f.key_down(name, None, false);
        assert_eq!(f.contents(), before, "{name}");
    }
    f.press("ctrl-shift-y");
    assert!(!f.shows("sheet-recording"));
    let moved = Some(("settings".into(), true));
    assert_eq!(f.binding("y", keys::CONTROL | keys::SHIFT), moved);
    assert_eq!(f.binding("/", keys::ALT), None);
}

#[test]
fn a_key_taken_from_a_preset_row_leaves_that_row_however_it_is_spelled() {
    let mut f = Fixture::new();
    let mut wrong = Vec::new();
    // The table and key a hand edit or the recorder writes, the row that loses the key, and every way a list
    // could still spell that key on the losing row.
    let mut current = "default";
    for (preset, table, key, owner, lost) in [
        ("default", "text", "T", "tags", &["SHIFT + T", "T"][..]),
        (
            "default",
            "text",
            "?",
            "keymapSheet",
            &["?", "SHIFT + /", "SHIFT + ?"][..],
        ),
        ("default", "ctrl", "Comma", "settings", &["CTRL + ,"][..]),
        (
            "default",
            "ctrlshift",
            "Greater",
            "toggleHidden",
            &["CTRL + SHIFT + .", "CTRL + SHIFT + >"][..],
        ),
        ("default", "code", "Return", "open", &["RETURN"][..]),
        ("default", "code", "F2", "rename", &["F2"][..]),
        // The key table spells mac's two-modifier rows as one word, supershift-z.
        (
            "mac",
            "super",
            "BracketLeft",
            "historyBack",
            &["SUPER + ["][..],
        ),
        ("mac", "supershift", "Z", "redo", &["SHIFT + SUPER + Z"][..]),
        (
            "mac",
            "superalt",
            "V",
            "movePaste",
            &["ALT + SUPER + V"][..],
        ),
    ] {
        if preset != current {
            f.preset(preset);
            current = preset;
        }
        let action = if owner == "rename" { "tags" } else { "rename" };
        f.load(&format!(
            "[[{table}]]\nkey = \"{key}\"\naction = \"{action}\"\nreplaces = \"{owner}\"\n"
        ));
        let case = format!("[[{table}]] {key}");
        let verdicts = f.open.view.read_with(&f.open.cx, |view, _| {
            let facts = &view.sheet.bindings.facts;
            facts.current_verdicts(preset).map(<[_]>::to_vec)
        });
        if verdicts != Some(vec![user::Verdict::Replaces(owner)]) {
            wrong.push(format!("{case}: not live, {verdicts:?}"));
            continue;
        }
        let left = f.row_keys(owner).unwrap_or_default();
        if let Some(kept) = left.split(" / ").find(|part| lost.contains(part)) {
            wrong.push(format!("{case}: {owner} still lists {kept} in {left:?}"));
        }
        let taken = f.row_keys(action).unwrap_or_default();
        let Some(drawn) = taken.split(" / ").find(|part| lost.contains(part)) else {
            wrong.push(format!(
                "{case}: {action} lists none of {lost:?} in {taken:?}"
            ));
            continue;
        };
        let custom = f.open.view.read_with(&f.open.cx, |view, _| {
            let sheet = &view.sheet;
            (
                sheet.custom_chord(action, drawn),
                sheet.custom_chord(owner, drawn),
            )
        });
        if custom != (true, false) {
            wrong.push(format!("{case}: custom mark on {drawn} is {custom:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_plain_letter_and_its_capital_stay_two_keys() {
    let mut f = Fixture::new();
    // g is cursorFirst and G is cursorLast. Taking g leaves G where it was: the two were once compared without
    // their case, so one edit emptied both rows.
    f.load("[[text]]\nkey = \"g\"\naction = \"rename\"\nreplaces = \"cursorFirst\"\n");
    let keys_of = |f: &Fixture, action: &str| f.row_keys(action).unwrap_or_default();
    let has = |keys: &str, key: &str| keys.split(" / ").any(|part| part == key);
    assert!(!has(&keys_of(&f, "cursorFirst"), "G"));
    assert!(has(&keys_of(&f, "cursorLast"), "SHIFT + G"));
    assert!(has(&keys_of(&f, "rename"), "G"));
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert!(view.sheet.custom_chord("rename", "G"));
        assert!(!view.sheet.custom_chord("rename", "SHIFT + G"));
        assert!(!view.sheet.custom_chord("cursorLast", "SHIFT + G"));
    });
    f.load("[[text]]\nkey = \"G\"\naction = \"rename\"\nreplaces = \"cursorLast\"\n");
    assert!(has(&keys_of(&f, "cursorFirst"), "G"));
    assert!(!has(&keys_of(&f, "cursorLast"), "SHIFT + G"));
    assert!(has(&keys_of(&f, "rename"), "SHIFT + G"));
}
