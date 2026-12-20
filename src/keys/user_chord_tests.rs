//! The verdicts Add Key and Remove act on, and the keys.toml change each one plans, read back through the parser.
use super::test_projection::projection;
use super::write::{apply, Change};
use super::*;
use crate::keys::{Input, ALT, CONTROL, PRESET_KEYS, SHIFT, SUPER};

fn none(_: &str) -> bool {
    false
}

fn press(key: &'static str, text: &'static str, modifiers: u8) -> [Option<Input<'static>>; 2] {
    [
        Some(Input {
            key,
            text,
            modifiers,
        }),
        None,
    ]
}

fn standing(text: &str, preset: &str) -> (UserKeys, Vec<Verdict>) {
    let keys = parse(text);
    let verdicts = keys.verdicts(preset, &none, &projection());
    (keys, verdicts)
}

// Plans the change on the file, writes it as the writer would and reads back the verdicts it leaves.
fn after(text: &str, change: &Change, preset: &str) -> (String, Vec<Verdict>) {
    let out = apply(text, change).expect("apply");
    let verdicts = standing(&out, preset).1;
    (out, verdicts)
}

#[test]
fn a_pressed_chord_is_free_taken_reserved_off_sheet_or_unwritable() {
    let (keys, verdicts) = standing("", "default");
    let chord = |inputs, action| keys.chord("default", inputs, action, &verdicts).0;
    assert_eq!(
        chord(press("k", "", CONTROL | SHIFT), "settings"),
        Chord::Free
    );
    assert_eq!(
        chord(press("c", "", CONTROL), "settings"),
        Chord::Preset("copy", None)
    );
    assert_eq!(chord(press("c", "", CONTROL), "copy"), Chord::Same);
    assert_eq!(chord(press("q", "", CONTROL), "settings"), Chord::Reserved);
    assert_eq!(chord(press("p", "", CONTROL), "settings"), Chord::Reserved);
    // [ steps tabs off the sheet, so only a hand edit changes it.
    assert_eq!(
        chord(press("BracketLeft", "[", 0), "settings"),
        Chord::OffSheet("tabPrevious")
    );
    // No keys.toml table holds ctrl with alt, alt with shift, ctrl with super or three modifiers.
    for mask in [
        CONTROL | ALT,
        ALT | SHIFT,
        CONTROL | SUPER,
        CONTROL | SHIFT | ALT,
        SUPER | ALT | SHIFT,
    ] {
        assert_eq!(
            chord(press("x", "", mask), "settings"),
            Chord::Unwritable,
            "{mask}"
        );
    }
    // A key no table can spell: the stroke is refused before any write.
    assert_eq!(
        keys.chord("default", press("\u{a7}", "\u{a7}", 0), "settings", &verdicts),
        (Chord::Unwritable, None)
    );
    // A chord the table leaves deliberately silent is Flea's.
    let (vim, vim_verdicts) = standing("", "vim");
    assert_eq!(
        vim.chord("vim", press("d", "d", 0), "settings", &vim_verdicts)
            .0,
        Chord::Reserved
    );
    let (mac, mac_verdicts) = standing("", "mac");
    assert_eq!(
        mac.chord("mac", press("x", "", CONTROL), "settings", &mac_verdicts)
            .0,
        Chord::Reserved
    );
}

#[test]
fn a_chord_a_user_entry_holds_names_that_entry() {
    let text = concat!(
        "[[ctrlshift]]\nkey = \"K\"\naction = \"settings\"\n",
        "[[ctrl]]\nkey = \"C\"\naction = \"none\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"E\"\naction = \"toggleHidden\"\nreplaces = \"eject\"\n",
    );
    let (keys, verdicts) = standing(text, "default");
    assert_eq!(
        verdicts,
        vec![
            Verdict::Live,
            Verdict::Removed("copy"),
            Verdict::Replaces("eject")
        ]
    );
    let chord = |inputs, action| keys.chord("default", inputs, action, &verdicts).0;
    assert_eq!(
        chord(press("k", "", CONTROL | SHIFT), "toggleHidden"),
        Chord::User(0)
    );
    assert_eq!(
        chord(press("k", "", CONTROL | SHIFT), "settings"),
        Chord::Same
    );
    assert_eq!(
        chord(press("c", "", CONTROL), "settings"),
        Chord::Removed(1)
    );
    assert_eq!(chord(press("e", "", CONTROL), "eject"), Chord::User(2));
    assert_eq!(chord(press("e", "", CONTROL), "toggleHidden"), Chord::Same);
}

#[test]
fn add_key_writes_a_plain_entry_or_takes_the_chord_with_replaces() {
    let (keys, verdicts) = standing("# mine\n", "default");
    let (chord, stroke) = keys.chord(
        "default",
        press("k", "", CONTROL | SHIFT),
        "settings",
        &verdicts,
    );
    let change = keys
        .add_key(&stroke.expect("stroke"), "settings", &chord)
        .expect("free");
    let (out, after_verdicts) = after("# mine\n", &change, "default");
    assert_eq!(
        out,
        "# mine\n\n[[ctrlshift]]\nkey = \"K\"\naction = \"settings\"\n"
    );
    assert_eq!(after_verdicts, vec![Verdict::Live]);

    let (chord, stroke) = keys.chord("default", press("c", "", CONTROL), "settings", &verdicts);
    let change = keys
        .add_key(&stroke.expect("stroke"), "settings", &chord)
        .expect("replace");
    let (out, after_verdicts) = after("", &change, "default");
    assert_eq!(
        out,
        "[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"copy\"\n"
    );
    assert_eq!(after_verdicts, vec![Verdict::Replaces("copy")]);
    for refused in [
        Chord::Same,
        Chord::Reserved,
        Chord::Unwritable,
        Chord::OffSheet("tabPrevious"),
    ] {
        let stroke = Stroke::new("c", CONTROL).expect("stroke");
        assert_eq!(
            keys.add_key(&stroke, "settings", &refused),
            Err(Refusal::Chord(refused.clone()))
        );
    }
}

#[test]
fn replace_on_a_user_chord_edits_that_entry_and_keeps_what_it_took() {
    let text = concat!(
        "[[ctrl]]\nkey = \"E\"\naction = \"toggleHidden\"\nreplaces = \"eject\"\n",
        "[[ctrl]]\nkey = \"C\"\naction = \"none\"\nreplaces = \"copy\"\n",
    );
    let (keys, verdicts) = standing(text, "default");
    let stroke = Stroke::new("e", CONTROL).expect("stroke");
    // Settings takes ctrl-e from the user's Hidden key; the chord stays taken from Eject.
    let (chord, _) = keys.chord("default", press("e", "", CONTROL), "settings", &verdicts);
    let (out, after_verdicts) = after(
        text,
        &keys.add_key(&stroke, "settings", &chord).expect("user"),
        "default",
    );
    assert!(
        out.ends_with("[[ctrl]]\nkey = \"E\"\naction = \"settings\"\nreplaces = \"eject\"\n"),
        "{out}"
    );
    assert_eq!(
        after_verdicts,
        vec![Verdict::Removed("copy"), Verdict::Replaces("eject")]
    );
    // Eject taking its own chord back is the preset's key again: the entry goes and nothing is added.
    let (chord, _) = keys.chord("default", press("e", "", CONTROL), "eject", &verdicts);
    let change = keys.add_key(&stroke, "eject", &chord).expect("back");
    assert_eq!(
        change,
        Change {
            drop: vec![0],
            ..Change::default()
        }
    );
    // A removed preset key is free; Add Key turns the Remove entry into a key that takes it.
    let stroke = Stroke::new("c", CONTROL).expect("stroke");
    let (chord, _) = keys.chord("default", press("c", "", CONTROL), "settings", &verdicts);
    assert_eq!(chord, Chord::Removed(1));
    let (out, after_verdicts) = after(
        text,
        &keys.add_key(&stroke, "settings", &chord).expect("removed"),
        "default",
    );
    assert!(
        out.ends_with("[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"copy\"\n"),
        "{out}"
    );
    assert_eq!(
        after_verdicts,
        vec![Verdict::Replaces("eject"), Verdict::Replaces("copy")]
    );
    let (chord, _) = keys.chord("default", press("c", "", CONTROL), "copy", &verdicts);
    assert_eq!(
        keys.add_key(&stroke, "copy", &chord).expect("restore"),
        Change {
            drop: vec![1],
            ..Change::default()
        }
    );
}

#[test]
fn remove_drops_a_users_entry_or_writes_none_for_a_preset_key() {
    let row = |preset: &str, keys: &str| {
        PRESET_KEYS
            .iter()
            .find(|row| row.preset == preset && row.keys == keys)
            .expect("row")
    };
    let (keys, _) = standing("", "default");
    let (out, verdicts) = after(
        "",
        &keys
            .remove_key(Held::Preset(row("all", "ctrl-right")))
            .expect("preset"),
        "default",
    );
    assert_eq!(
        out,
        "[[ctrl]]\nkey = \"Right\"\naction = \"none\"\nreplaces = \"openInPlace\"\n"
    );
    assert_eq!(verdicts.len(), 1);
    // The test projection samples no arrow keys, so the read-back verdict is checked on a chord it does sample.
    let (_, verdicts) = after(
        "",
        &keys
            .remove_key(Held::Preset(row("all", "ctrl-w")))
            .expect("preset"),
        "default",
    );
    assert_eq!(verdicts, vec![Verdict::Removed("tabClose")]);
    assert_eq!(
        keys.remove_key(Held::Preset(row("all", "ctrl-p"))),
        Err(Refusal::Chord(Chord::OffSheet("print")))
    );
    let text = "[[ctrlshift]]\nkey = \"K\"\naction = \"settings\"\n";
    let (keys, _) = standing(text, "default");
    assert_eq!(
        keys.remove_key(Held::User(0)),
        Ok(Change {
            drop: vec![0],
            ..Change::default()
        })
    );
    assert_eq!(keys.remove_key(Held::User(1)), Err(Refusal::Changed));
}

#[test]
fn punctuation_uses_the_same_names_on_disk_and_at_dispatch() {
    for (symbol, name) in crate::keys::punctuation::PUNCTUATION {
        let symbol_value = format!("{symbol:?}");
        let literal = format!("[[alt]]\nkey = {symbol_value}\naction = \"settings\"\n");
        assert_eq!(parse(&literal).bindings[0].key, name);
        let stroke = Stroke::new(symbol, ALT).unwrap();
        assert_eq!(stroke.key, name);
        assert_eq!(Some(&stroke), Stroke::new(name, ALT).as_ref());
        let change = UserKeys::default()
            .add_key(&stroke, "settings", &Chord::Free)
            .unwrap();
        let text = apply("", &change).unwrap();
        let keys = parse(&text);
        assert!(keys.problems.is_empty(), "{text}");
        assert_eq!(keys.bindings[0].sheet_keys(), format!("alt-{symbol}"));
        assert!(keys.bindings[0].matches(Input {
            key: name,
            text: "",
            modifiers: ALT
        }));
    }
}

#[test]
fn every_writable_modifier_set_lands_in_its_table_and_reads_back_as_the_same_chord() {
    for (mask, table) in [
        (0, "[[code]]\n"),
        (SHIFT, "[[shift]]\n"),
        (CONTROL, "[[ctrl]]\n"),
        (CONTROL | SHIFT, "[[ctrlshift]]\n"),
        (ALT, "[[alt]]\n"),
        (SUPER, "[[super]]\n"),
        (SUPER | SHIFT, "[[supershift]]\n"),
        (SUPER | ALT, "[[superalt]]\n"),
    ] {
        let stroke = Stroke::new("pagedown", mask).expect("writable");
        let (keys, _) = standing("", "default");
        let out = apply(
            "",
            &keys
                .add_key(&stroke, "settings", &Chord::Free)
                .expect("add"),
        )
        .expect("apply");
        assert_eq!(
            out,
            format!("{table}key = \"PageDown\"\naction = \"settings\"\n")
        );
        let back = parse(&out).bindings;
        let input = Input {
            key: "pagedown",
            text: "",
            modifiers: mask,
        };
        assert!(
            back.len() == 1 && back[0].matches(input) && back[0].mask == mask,
            "{mask}"
        );
    }
    for mask in 0..=crate::keys::MODIFIER_MASK {
        let writable = [
            0,
            SHIFT,
            CONTROL,
            CONTROL | SHIFT,
            ALT,
            SUPER,
            SUPER | SHIFT,
            SUPER | ALT,
        ]
        .contains(&mask);
        assert_eq!(Stroke::new("k", mask).is_some(), writable, "{mask}");
    }
    assert_eq!(Stroke::new("f7", 0).map(|s| s.key), Some("F7".into()));
    assert_eq!(
        Stroke::new("return", CONTROL).map(|s| s.key),
        Some("Return".into())
    );
}

#[test]
fn reset_removes_every_entry_naming_the_action_and_reset_all_every_binding() {
    let text = concat!(
        "# top\n[[ctrl]]\nkey = \"E\"\naction = \"toggleHidden\"\nreplaces = \"eject\"\n",
        "[[ctrl]]\nkey = \"T\"\naction = \"none\"\nreplaces = \"openTerminal\"\n",
        "[[preset]]\nname = \"vim\"\nmods = \"alt\"\nkey = \"T\"\naction = \"openTerminal\"\n",
        "# between\n[[ctrlshift]]\nkey = \"K\"\naction = \"launchRockets\"\n",
        "[[ctrl]]\nkey = \"Nope\"\naction = \"copy\"\n# end\n",
    );
    let (keys, _) = standing(text, "default");
    assert!(keys.touches("openTerminal") && keys.touches("eject") && !keys.touches("copy"));
    assert_eq!(keys.reset_action("openTerminal").drop, vec![1, 2]);
    let out = apply(text, &keys.reset_all()).expect("reset all");
    assert_eq!(
        out,
        "# top\n# between\n[[ctrl]]\nkey = \"Nope\"\naction = \"copy\"\n# end\n"
    );
    assert!(parse(&out).bindings.is_empty());
}
