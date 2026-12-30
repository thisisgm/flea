//! `replaces` and Remove entries on a real Shell: a user key beats the key table only for the action it names.
use super::user_keys::Bound;
use super::user_keys_tests::{await_keys, cleanup, mount, scratch, settings_open};
use crate::{backend::Backend, state::Shell};
use flea::{
    ipc::wire::Reply,
    keys::user::{
        self,
        write::{save, Seen},
        Chord, Stroke, Verdict,
    },
};
use gpui::TestAppContext;
use std::path::PathBuf;

#[gpui::test]
fn a_key_with_replaces_runs_instead_of_the_presets_action(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(
        &file,
        "[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"copy\"\n",
    )
    .unwrap();
    let (shell, mut cx) = mount(cx, file);
    shell.update(&mut cx, |shell, _| {
        let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
        assert_eq!(verdicts, &[Verdict::Replaces("copy")]);
        assert!(
            shell.user_keys.said.is_empty(),
            "a key that takes its chord is no refusal"
        );
        let event = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("ctrl-c").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        assert_eq!(
            shell.user_override("default", &event, gpui::Modifiers::default(), "copy"),
            Some(Some(Bound::Builtin("settings")))
        );
    });
    cx.simulate_keystrokes("ctrl-c");
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(settings_open(shell, window, cx), Reply::value("true"))
    });
    cleanup(&root);
}

#[gpui::test]
fn replaces_naming_another_action_leaves_the_presets_key_alone(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(
        &file,
        "[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"paste\"\n",
    )
    .unwrap();
    let (shell, mut cx) = mount(cx, file);
    shell.update(&mut cx, |shell, _| {
        let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
        assert_eq!(verdicts, &[Verdict::Taken("copy")]);
        let event = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("ctrl-c").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        // No override, so the table's copy is what ctrl-c dispatches.
        assert_eq!(
            shell.user_override("default", &event, gpui::Modifiers::default(), "copy"),
            None
        );
    });
    cx.simulate_keystrokes("ctrl-c");
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(settings_open(shell, window, cx), Reply::value("false"))
    });
    cleanup(&root);
}

#[gpui::test]
fn a_remove_entry_silences_only_its_chord_until_it_goes(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(
        &file,
        "[[ctrl]]\nkey = \"Comma\"\naction = \"none\"\nreplaces = \"settings\"\n",
    )
    .unwrap();
    let (shell, mut cx) = mount(cx, file.clone());
    shell.update(&mut cx, |shell, _| {
        let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
        assert_eq!(verdicts, &[Verdict::Removed("settings")]);
    });
    cx.simulate_keystrokes("ctrl-,");
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(settings_open(shell, window, cx), Reply::value("false"))
    });
    // The same press with the entry gone is the preset's again: the negative control.
    std::fs::write(&file, "# no keys\n").unwrap();
    await_keys(|| {
        cx.run_until_parked();
        shell.update(&mut cx, |shell, _| {
            shell.user_keys.facts.keys.bindings.is_empty()
        })
    });
    cx.simulate_keystrokes("ctrl-,");
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(settings_open(shell, window, cx), Reply::value("true"))
    });
    cleanup(&root);
}

// The writer saves outside both windows, as the sheet will; each open window's watch reloads it.
#[gpui::test]
fn a_key_the_writer_adds_is_reloaded_in_every_window(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch();
    let file = root.join("flea/keys.toml");
    let window = |file: PathBuf| {
        move |window: &mut gpui::Window, cx: &mut gpui::Context<Shell>| {
            let (backend, _requests) = Backend::test_channel();
            let mut shell = crate::state::tests::shell_with(backend, cx);
            shell.launch.settings.data = flea::uistate::from_file("{}");
            shell.user_keys.path = Some(file);
            super::user_keys::test_fixture::seed(&mut shell, cx);
            shell.follow_user_keys(window, cx);
            shell
        }
    };
    let first = cx.add_window(window(file.clone()));
    let second = cx.add_window(window(file.clone()));
    cx.run_until_parked();
    assert!(!file.exists());
    let stroke = Stroke::new("y", flea::keys::CONTROL | flea::keys::SHIFT).unwrap();
    let change = user::UserKeys::default()
        .add_key(&stroke, "settings", &Chord::Free)
        .unwrap();
    let then = first
        .update(cx, |shell, _, _| shell.user_keys.path.clone())
        .unwrap()
        .map(|path| user::write::seen(&path).unwrap());
    assert_eq!(then, Some(Seen::Absent));
    assert_eq!(
        save(&file, &Seen::Absent, &change),
        Ok(user::write::Saved::Written)
    );
    await_keys(|| {
        cx.run_until_parked();
        [first, second].iter().all(|handle| {
            handle
                .update(cx, |shell, _, _| {
                    !shell.user_keys.facts.keys.bindings.is_empty()
                })
                .unwrap()
        })
    });
    let event = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("ctrl-shift-y").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    for handle in [first, second] {
        handle
            .update(cx, |shell, _, _| {
                let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
                assert_eq!(verdicts, &[Verdict::Live]);
                assert_eq!(
                    shell.user_key("default", &event, gpui::Modifiers::default()),
                    Some(Bound::Builtin("settings"))
                );
            })
            .unwrap();
    }
    cleanup(&root);
}

#[gpui::test]
fn shortcuts_from_before_the_upgrade_keep_their_chords(cx: &mut TestAppContext) {
    use crate::window::dispatch::test_shell::{land, row};

    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(
        &file,
        include_str!("../../../../tests/fixtures/shortcut-upgrade.toml"),
    )
    .unwrap();
    let expected = [
        ("n", "nextJumpMatch", "duplicate"),
        (";", "jumpTo", "mkdir"),
        ("ctrl-j", "jumpTo", "duplicate"),
        ("ctrl-shift-p", "commandPalette", "mkdir"),
        ("shift-n", "prevJumpMatch", "duplicate"),
    ];
    for preset in flea::keys::PRESETS {
        let (backend, mut read) = Backend::test_lines();
        let mut requested = std::iter::from_fn(&mut read);
        let (shell, mut cx) = super::user_keys_tests::mount_with_backend(
            cx,
            file.clone(),
            backend,
            |shell, window, cx| {
                shell.launch.settings.data =
                    flea::uistate::from_file(&format!(r#"{{"keys":"{preset}"}}"#));
                shell.user_keys.sample_keys = Some(super::user_keys::test_fixture::samples);
                shell.follow_user_keys(window, cx);
            },
        );
        land(&shell, &mut cx, "/files", vec![row("notes.txt", false)], 1);
        let _ = requested.by_ref().count();
        for (stroke, _, command) in expected {
            cx.simulate_keystrokes(stroke);
            assert!(
                requested
                    .by_ref()
                    .any(|line| { flea::json::field_str(&line, "c").as_deref() == Some(command) }),
                "{preset} {stroke} must request {command}"
            );
        }
        shell.update_in(&mut cx, |shell, window, cx| {
            let verdicts = shell.user_keys.facts.current_verdicts(preset).unwrap();
            assert_eq!(
                verdicts,
                &expected.map(|(_, from, _)| Verdict::Replaces(from))
            );
            assert!(shell.user_keys.said.is_empty());
            shell.open_sheet(window, cx);
            let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
            let shows_n = |keycaps: &str| keycaps.split(" / ").any(|key| key == "n");
            assert!(sheet
                .ranked
                .iter()
                .any(|row| row.action == "duplicate" && shows_n(&row.keys)));
            assert!(sheet
                .ranked
                .iter()
                .filter(|row| row.action == "nextJumpMatch")
                .all(|row| !shows_n(&row.keys)));
        });
    }
    cleanup(&root);
}
