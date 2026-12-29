//! `replaces` and `action = "none"`: a user key beats the preset only for the action it names, in every preset.
use super::test_projection::projection;
use super::*;
use crate::keys::{
    binding_rows, lookup, Binding, Context, Frontend, Input, Match, CONTROL, PRESETS,
};

fn none(_: &str) -> bool {
    false
}

// The preset's own rows the projection can press: one-character keys and the named keys it samples.
fn pressable(preset: &str) -> Vec<&'static Binding> {
    binding_rows(preset, Frontend::Gui)
        .filter(|row| {
            let one =
                row.key.chars().count() == 1 && row.key.chars().all(|c| c.is_ascii_alphanumeric());
            let named =
                ["Return", "Tab", "Escape", "Space"].contains(&row.key) || row.key.starts_with('F');
            row.mods != "text" && (one || named) || row.mods == "text" && one
        })
        .filter(|row| {
            !RESERVED
                .iter()
                .any(|(mask, key)| *mask == row.mask && row.key.eq_ignore_ascii_case(key))
        })
        .filter(|row| builtin(row.action).is_some())
        .filter(|row| {
            lookup(preset, Context::Listing, Frontend::Gui, row.input())
                == Match::Action(row.action)
        })
        .collect()
}

fn entry(row: &Binding, action: &str, replaces: &str) -> String {
    let (table, extra) = match row.mods {
        "ctrl" | "shift" | "ctrlshift" | "text" => (row.mods.to_owned(), String::new()),
        "none" => ("code".to_owned(), String::new()),
        mods => (
            "preset".to_owned(),
            format!("name = \"all\"\nmods = \"{mods}\"\n"),
        ),
    };
    format!(
        "[[{table}]]\n{extra}key = \"{}\"\naction = \"{action}\"\nreplaces = \"{replaces}\"\n",
        row.key
    )
}

fn other(action: &str) -> &'static str {
    if action == "toggleHidden" {
        "settings"
    } else {
        "toggleHidden"
    }
}

#[test]
fn replaces_takes_every_preset_chord_from_the_action_it_names_and_nothing_else() {
    for preset in PRESETS {
        let rows = pressable(preset);
        assert!(rows.len() > 20, "{preset}: {}", rows.len());
        for row in rows {
            let mine = other(row.action);
            let plain = parse(&entry(row, mine, row.action).replace("replaces", "# replaces"));
            let expected = match row.action {
                "jumpTo" | "nextJumpMatch" | "prevJumpMatch" | "commandPalette" | "toggleFullscreen" => {
                    Verdict::Replaces(row.action)
                }
                _ => Verdict::Taken(row.action),
            };
            assert_eq!(
                plain.verdicts(preset, &none, &projection()),
                vec![expected],
                "{preset} {}",
                row.keys
            );
            let keys = parse(&entry(row, mine, row.action));
            assert!(keys.problems.is_empty(), "{:?}", keys.problems);
            let verdicts = keys.verdicts(preset, &none, &projection());
            assert_eq!(
                verdicts,
                vec![Verdict::Replaces(row.action)],
                "{preset} {}",
                row.keys
            );
            let found = keys.find_override(preset, row.input(), row.action, &none, &verdicts);
            assert_eq!(
                found.flatten().map(|b| b.action.as_str()),
                Some(mine),
                "{preset} {}",
                row.keys
            );
            // A key the preset gives another action stays on it: the entry is refused there, never run.
            assert_eq!(
                keys.find_override(preset, row.input(), "notAnAction", &none, &verdicts),
                None
            );
            let wrong = parse(&entry(
                row,
                mine,
                if row.action == "copy" {
                    "paste"
                } else {
                    "copy"
                },
            ));
            assert_eq!(
                wrong.verdicts(preset, &none, &projection()),
                vec![Verdict::Taken(row.action)],
                "{preset} {}",
                row.keys
            );
        }
    }
}

#[test]
fn remove_unbinds_only_the_chord_it_names_for_the_action_it_names() {
    for preset in PRESETS {
        for row in pressable(preset) {
            let keys = parse(&entry(row, NONE, row.action));
            let verdicts = keys.verdicts(preset, &none, &projection());
            assert_eq!(
                verdicts,
                vec![Verdict::Removed(row.action)],
                "{preset} {}",
                row.keys
            );
            assert_eq!(
                keys.find_override(preset, row.input(), row.action, &none, &verdicts),
                Some(None)
            );
            assert!(keys.find(preset, row.input(), &none, &verdicts).is_none());
            // Every other key the action has in this preset still runs it.
            for twin in binding_rows(preset, Frontend::Gui)
                .filter(|twin| twin.action == row.action && twin.keys != row.keys)
            {
                assert_eq!(
                    keys.find_override(preset, twin.input(), row.action, &none, &verdicts),
                    None,
                    "{preset} {}",
                    twin.keys
                );
            }
            let wrong = parse(&entry(row, NONE, other(row.action)));
            assert_eq!(
                wrong.verdicts(preset, &none, &projection()),
                vec![Verdict::Taken(row.action)]
            );
        }
    }
}

#[test]
fn a_custom_key_never_takes_another_actions_chord_when_the_preset_changes() {
    // ctrl-k: eject wherever a preset binds it there, kept by whatever else a preset gives it.
    let mut checked = 0;
    for preset in PRESETS {
        for row in pressable(preset) {
            let keys = parse(&entry(row, "toggleHidden", row.action));
            for elsewhere in PRESETS {
                let found = lookup(elsewhere, Context::Listing, Frontend::Gui, row.input());
                let verdict = &keys.verdicts(elsewhere, &none, &projection())[0];
                match found {
                    Match::Action(action) if action == row.action => {
                        assert_eq!(*verdict, Verdict::Replaces(action))
                    }
                    Match::Action(action) => {
                        checked += 1;
                        assert_eq!(*verdict, Verdict::Taken(action), "{elsewhere} {}", row.keys);
                    }
                    Match::Suppressed => assert_eq!(*verdict, Verdict::Taken("")),
                    Match::Unbound => assert!(
                        matches!(verdict, Verdict::Live | Verdict::Taken(_)),
                        "{elsewhere} {} {verdict:?}",
                        row.keys
                    ),
                }
            }
        }
    }
    assert!(
        checked > 0,
        "no chord means different actions in two presets"
    );
}

#[test]
fn reserved_plugin_and_repeated_chords_keep_their_verdicts_with_replaces() {
    let keys = parse(concat!(
        "[[ctrl]]\nkey = \"Q\"\naction = \"settings\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"C\"\naction = \"example.checksums:sha256\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"C\"\naction = \"none\"\nreplaces = \"copy\"\n",
    ));
    let plugin = |id: &str| id == "example.checksums:sha256";
    assert_eq!(
        keys.verdicts("default", &plugin, &projection()),
        vec![
            Verdict::Taken(""),
            Verdict::Replaces("copy"),
            Verdict::Repeated,
            Verdict::Repeated
        ]
    );
    let input = Input {
        key: "c",
        text: "",
        modifiers: CONTROL,
    };
    let verdicts = keys.verdicts("default", &plugin, &projection());
    let found = keys
        .find_override("default", input, "copy", &plugin, &verdicts)
        .flatten();
    assert_eq!(found.map(|b| b.line), Some(5));
    // With its plugin off the first entry is inactive, and the next line takes the chord.
    let off = keys.verdicts("default", &none, &projection());
    assert_eq!(
        off[1..],
        [
            Verdict::Inactive,
            Verdict::Replaces("copy"),
            Verdict::Repeated
        ]
    );
}

#[test]
fn a_remove_entry_holds_its_chord_only_where_it_removes_something() {
    let keys = parse(concat!(
        "[[ctrl]]\nkey = \"C\"\naction = \"none\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"copy\"\n",
        "[[ctrlshift]]\nkey = \"K\"\naction = \"none\"\nreplaces = \"copy\"\n",
        "[[ctrlshift]]\nkey = \"K\"\naction = \"settings\"\n",
    ));
    assert_eq!(
        keys.verdicts("default", &none, &projection()),
        vec![
            Verdict::Removed("copy"),
            Verdict::Repeated,
            Verdict::Removed("copy"),
            Verdict::Live
        ]
    );
}

#[test]
fn replaces_must_name_a_builtin_and_v043_meanings_hold_without_it() {
    let keys = parse(concat!(
        "[[ctrl]]\nkey = \"E\"\naction = \"settings\"\nreplaces = \"launchRockets\"\n",
        "[[ctrl]]\nkey = \"E\"\naction = \"settings\"\nreplaces = \"example.checksums:sha256\"\n",
        "[[preset]]\nname = \"mac\"\nmods = \"alt\"\nkey = \"E\"\naction = \"none\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"T\"\naction = \"none\"\n",
    ));
    let details: Vec<_> = keys
        .problems
        .iter()
        .map(|p| (p.line, p.detail.as_str()))
        .collect();
    assert_eq!(
        details,
        vec![
            (1, "unknown replaces launchRockets"),
            (5, "unknown replaces example.checksums:sha256")
        ]
    );
    assert_eq!(keys.bindings.len(), 2);
    assert_eq!(keys.bindings[0].replaces.as_deref(), Some("copy"));
    assert!(keys.bindings[0].removes());
    // `none` without `replaces` names no action, as in v0.4.3.
    assert!(!keys.bindings[1].removes());
    assert_eq!(
        keys.verdicts("default", &none, &projection())[1],
        Verdict::Unknown
    );
}

#[test]
fn replace_in_a_second_preset_adds_an_entry_that_is_no_repeat_in_the_first() {
    // A chord two presets give to different built-in actions.
    let (row, there, theirs) = PRESETS
        .iter()
        .flat_map(|preset| pressable(preset))
        .filter(|row| row.mods != "text")
        .find_map(|row| {
            PRESETS.iter().find_map(|elsewhere| {
                match lookup(elsewhere, Context::Listing, Frontend::Gui, row.input()) {
                    Match::Action(action) if action != row.action && builtin(action).is_some() => {
                        Some((row, *elsewhere, action))
                    }
                    _ => None,
                }
            })
        })
        .expect("a chord two presets disagree on");
    let here = PRESETS
        .iter()
        .copied()
        .find(|preset| {
            lookup(preset, Context::Listing, Frontend::Gui, row.input())
                == Match::Action(row.action)
        })
        .expect("its own preset");
    let mine = ["toggleHidden", "settings", "selectAll"]
        .into_iter()
        .find(|action| *action != row.action && *action != theirs)
        .expect("a third action");
    let first = parse(&entry(row, mine, row.action));
    let verdicts = first.verdicts(there, &none, &projection());
    assert_eq!(verdicts, vec![Verdict::Taken(theirs)]);
    let inputs = [Some(row.input()), None];
    let (chord, stroke) = first.chord(there, inputs, mine, &verdicts);
    // The entry already takes the chord from another action, so Replace writes a second entry for the same key.
    assert_eq!(chord, Chord::Preset(theirs, None));
    let change = first
        .add_key(&stroke.expect("stroke"), mine, &chord)
        .expect("replace there");
    let both = parse(&write::apply(&entry(row, mine, row.action), &change).expect("apply"));
    assert_eq!(
        both.verdicts(there, &none, &projection()),
        vec![Verdict::Taken(theirs), Verdict::Replaces(theirs)],
        "{} in {there}",
        row.keys
    );
    assert_eq!(
        both.verdicts(here, &none, &projection()),
        vec![Verdict::Replaces(row.action), Verdict::Taken(row.action)],
        "{} in {here}",
        row.keys
    );
}

#[test]
fn replace_in_a_second_preset_adds_replaces_to_a_plain_entry_in_place() {
    // A chord one preset leaves free and another gives to a built-in action.
    let (row, free) = PRESETS
        .iter()
        .flat_map(|preset| pressable(preset))
        .filter(|row| row.mods != "text")
        .find_map(|row| {
            PRESETS
                .iter()
                .copied()
                .find(|preset| {
                    lookup(preset, Context::Listing, Frontend::Gui, row.input()) == Match::Unbound
                })
                .map(|free| (row, free))
        })
        .expect("a chord one preset leaves free");
    let there = PRESETS
        .iter()
        .copied()
        .find(|preset| {
            lookup(preset, Context::Listing, Frontend::Gui, row.input())
                == Match::Action(row.action)
        })
        .expect("its own preset");
    let mine = other(row.action);
    let text = entry(row, mine, "").replace("replaces = \"\"\n", "");
    let plain = parse(&text);
    assert_eq!(
        plain.verdicts(free, &none, &projection()),
        vec![Verdict::Live],
        "{} in {free}",
        row.keys
    );
    let verdicts = plain.verdicts(there, &none, &projection());
    assert_eq!(verdicts, vec![Verdict::Taken(row.action)]);
    let (chord, stroke) = plain.chord(there, [Some(row.input()), None], mine, &verdicts);
    assert_eq!(chord, Chord::Preset(row.action, Some(0)));
    let change = plain
        .add_key(&stroke.expect("stroke"), mine, &chord)
        .expect("replace");
    let out = write::apply(&text, &change).expect("apply");
    assert_eq!(out, format!("{text}replaces = \"{}\"\n", row.action));
    let one = parse(&out);
    assert_eq!(
        one.verdicts(there, &none, &projection()),
        vec![Verdict::Replaces(row.action)]
    );
    assert_eq!(
        one.verdicts(free, &none, &projection()),
        vec![Verdict::Live]
    );
}

#[test]
fn remove_takes_every_entry_of_one_key_in_every_preset() {
    let keys = parse(concat!(
        "[[ctrl]]\nkey = \"Y\"\naction = \"copyPath\"\nreplaces = \"redo\"\n",
        "[[ctrl]]\nkey = \"E\"\naction = \"copyPath\"\n",
        "[[ctrl]]\nkey = \"y\"\naction = \"copyPath\"\nreplaces = \"copy\"\n",
        "[[ctrl]]\nkey = \"Y\"\naction = \"settings\"\n",
    ));
    assert_eq!(
        keys.remove_key(Held::User(2)).expect("remove").drop,
        vec![0, 2]
    );
}
