//! Regression tests for Command Palette focus, dispatch completeness, Trash, live user keys, and paging.
use super::command_palette_tests::shell_with_files;
use flea::keys::{actions, user, Context as KeyContext};
use flea::ui_logic_trash_browser::rows::TrashRow;
use gpui::TestAppContext;

#[gpui::test]
fn command_palette_tab_and_shift_tab_never_trap_keyboard(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt"], cx);
    // 1. Tab then Escape closes palette and restores listing focus.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(
            shell.settings.sheet.is_none(),
            "Escape after Tab closes palette"
        );
    });

    // 2. Tab then Down, typing, Shift+Tab, and Enter still work cleanly.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    let initial = shell.read_with(&cx, |s, cx| {
        s.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor
    });
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let moved = shell.read_with(&cx, |s, cx| {
        s.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor
    });
    assert_ne!(moved, initial, "Down arrow still moves cursor after Tab");
    cx.simulate_keystrokes("g r i d");
    cx.run_until_parked();
    shell.read_with(&cx, |s, cx| {
        let sheet = &s.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert_eq!(sheet.query, "grid", "typing still works after Tab");
        assert!(
            !sheet.palette_highlight(0).0.is_empty(),
            "highlights cached"
        );
    });
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(
            shell.settings.sheet.is_none(),
            "Enter works after Shift+Tab"
        );
        assert_eq!(shell.view, crate::window::startup::View::Grid);
    });
}

#[gpui::test]
fn command_palette_every_enabled_command_dispatches_and_includes_print(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt"], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    let actions_list: Vec<(String, bool)> = shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        sheet
            .ranked
            .iter()
            .filter(|row| row.section == 0)
            .map(|row| (row.action.clone(), row.disabled))
            .collect()
    });
    assert!(
        actions_list
            .iter()
            .any(|(a, disabled)| a == "print" && !disabled),
        "Print is listed and enabled in the Command Palette"
    );
    for forbidden in [
        "copyName",
        "copyPatch",
        "copyQuoted",
        "copyRelative",
        "copyStem",
        "copyUri",
        "markdownView",
        "menuRight",
        "mute",
        "keepResults",
        "nextSheet",
        "pasteAbsoluteLink",
        "pasteHardLink",
        "pasteLink",
        "playPause",
        "previewBackground",
        "previousSheet",
        "seekBack",
        "seekForward",
        "tag1",
        "tag7",
        "toggleWrap",
        "zoomFit",
    ] {
        assert!(
            !actions_list.iter().any(|(a, _)| a == forbidden),
            "non-listing built-in {forbidden} must not appear as section-0 command"
        );
    }
    for (action, disabled) in &actions_list {
        assert!(
            actions::available_in(action, KeyContext::Listing),
            "section-0 palette command {action} must be available in Listing"
        );
        if *disabled {
            continue;
        }
        // Skip actions that spawn external desktop apps or new OS processes; verify every other command live.
        if matches!(
            action.as_str(),
            "windowNew"
                | "openTerminal"
                | "openAgent"
                | "open"
                | "print"
                | "eject"
                | "viewDual"
                | "tabNew"
                | "openTab"
                | "openTrash"
        ) {
            continue;
        }
        let (probe, mut pcx, _) = shell_with_files(&["notes.txt"], &mut cx);
        let id = action.clone();
        pcx.simulate_keystrokes("ctrl-shift-p");
        pcx.run_until_parked();
        probe.update(&mut pcx, |shell, cx| {
            let view = shell.settings.sheet.as_ref().unwrap();
            view.update(cx, |view, cx| {
                let pos = view
                    .sheet
                    .ranked
                    .iter()
                    .position(|r| r.section == 0 && r.action == id)
                    .unwrap_or_else(|| panic!("missing {id} in probe palette"));
                view.sheet.cursor = pos;
                view.sheet.moved = true;
                cx.notify();
            });
        });
        pcx.run_until_parked();
        pcx.simulate_keystrokes("enter");
        pcx.run_until_parked();
        probe.read_with(&pcx, |shell, cx| {
            let status = shell.panes[0]
                .as_ref()
                .map(|h| h.status.to_string())
                .unwrap_or_default();
            assert!(
                !status.to_lowercase().contains("not available yet"),
                "enabled command {id} failed with pane status: {status}"
            );
            if let Some(line) = &shell.settings.messages {
                for note in line.read(cx).messages().errors() {
                    assert!(
                        !note.text.to_lowercase().contains("not available yet"),
                        "enabled command {id} failed with error note: {}",
                        note.text
                    );
                }
            }
        });
    }
}

#[gpui::test]
fn command_palette_trash_uses_trash_eligibility_and_hides_listing_only_actions(
    cx: &mut TestAppContext,
) {
    // Empty listing behind Trash, two real items inside Trash.
    let (shell, mut cx, _) = shell_with_files(&[], cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.mount_trash(window, cx);
        let trash = shell.trash.as_ref().unwrap();
        trash.pane.update(cx, |pane, cx| {
            pane.host.open("");
            pane.host.view.landing = false;
            pane.host.view.total = 2;
            pane.host.view.rows = vec![
                TrashRow {
                    uri: "trash:///old.txt".into(),
                    original: "/home/test/old.txt".into(),
                    ..Default::default()
                },
                TrashRow {
                    uri: "trash:///older.txt".into(),
                    original: "/home/test/older.txt".into(),
                    ..Default::default()
                },
            ];
            pane.host
                .view
                .choose(0, flea::ui_logic_trash_browser::selection::Extend::No);
            cx.notify();
        });
    });
    cx.run_until_parked_with_frame();
    shell.update_in(&mut cx, |shell, window, cx| shell.open_palette(window, cx));
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let select_all = sheet
            .ranked
            .iter()
            .find(|r| r.action == "selectAll")
            .expect("selectAll present in Trash");
        assert!(
            !select_all.disabled,
            "selectAll is enabled when Trash has items even over an empty listing"
        );
        let del_perm = sheet
            .ranked
            .iter()
            .find(|r| r.action == "deletePermanently")
            .expect("deletePermanently present in Trash");
        assert!(
            !del_perm.disabled,
            "deletePermanently is enabled when Trash has items"
        );
        for leaked in ["openInPlace", "closeInPlace", "print"] {
            assert!(
                !sheet.ranked.iter().any(|r| r.action == leaked),
                "listing-only action {leaked} must not leak into Trash palette"
            );
        }
    });

    // N7: sidebar updates (e.g. Trash count change) keep Trash menu highlight intact.
    cx.simulate_keystrokes("r e s t o r e");
    cx.run_until_parked();
    shell.update(&mut cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().unwrap().clone();
        view.update(cx, |view, _| {
            let pos = view
                .sheet
                .ranked
                .iter()
                .position(|r| r.menu_action == "restoreAll")
                .expect("Restore all ranked for query restore");
            view.sheet.cursor = pos;
        });
        shell.rail_trash_count(5, cx);
    });
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert_eq!(
            sheet.ranked[sheet.cursor].menu_action, "restoreAll",
            "sidebar Trash count update must keep Restore all highlighted"
        );
    });
}

#[gpui::test]
fn command_palette_reflects_user_keybinding_overrides_and_custom_bindings(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt"], cx);
    let toml = concat!(
        "[[ctrl]]\nkey = \"C\"\naction = \"settings\"\nreplaces = \"copy\"\n\n",
        "[[ctrlshift]]\nkey = \"Y\"\naction = \"toggleHidden\"\n\n",
        "[[ctrlshift]]\nkey = \"U\"\naction = \"newFile\"\n\n",
        "[[ctrlshift]]\nkey = \"D\"\naction = \"goto\"\npath = \"/tmp\"\n",
    );
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.user_keys.sample_keys = Some(crate::window::user_keys::test_fixture::samples);
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys = user::parse(toml);
        shell.user_keys_changed(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let keys_of = |action: &str| {
            let idx = sheet
                .ranked
                .iter()
                .position(|r| r.action == action)
                .unwrap_or_else(|| panic!("missing action {action}"));
            sheet.result_keys(idx).to_owned()
        };
        let copy_keys = keys_of("copy");
        assert!(
            !copy_keys.contains("CTRL + C"),
            "Copy must drop taken Ctrl+C, got: {copy_keys}"
        );
        assert!(
            copy_keys.contains('Y'),
            "Copy keeps its remaining Y key, got: {copy_keys}"
        );
        let settings_keys = keys_of("settings");
        assert!(
            settings_keys.contains("CTRL + C"),
            "Settings gains rebound Ctrl+C, got: {settings_keys}"
        );
        let hidden_keys = keys_of("toggleHidden");
        assert!(
            hidden_keys.contains("CTRL + SHIFT + Y"),
            "Toggle hidden gains custom Ctrl+Shift+Y, got: {hidden_keys}"
        );
        let new_file_keys = keys_of("newFile");
        assert!(
            new_file_keys.contains("CTRL + SHIFT + U"),
            "Unbound newFile gains custom Ctrl+Shift+U, got: {new_file_keys}"
        );
        let goto_keys = keys_of(&user::goto_row("/tmp"));
        assert!(
            goto_keys.contains("CTRL + SHIFT + D"),
            "Custom goto binding appears in palette with Ctrl+Shift+D, got: {goto_keys}"
        );
    });
}

#[gpui::test]
fn command_palette_page_keys_clamp_and_enter_recovers_after_reload(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt"], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    // PageUp at top clamps to 0 instead of wrapping to bottom.
    cx.simulate_keystrokes("pageup");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        assert_eq!(
            shell.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor,
            0
        );
    });
    // Repeated PageDown clamps to last row instead of wrapping to 0.
    let last = shell.read_with(&cx, |shell, cx| {
        shell
            .settings
            .sheet
            .as_ref()
            .unwrap()
            .read(cx)
            .sheet
            .ranked
            .len()
            - 1
    });
    for _ in 0..30 {
        cx.simulate_keystrokes("pagedown");
    }
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        assert_eq!(
            shell.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor,
            last
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Folder-reload Enter safety: palette opened while LIST_BUSY still executes once pane is idle.
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.open_palette(window, cx);
        shell
            .settings
            .sheet
            .as_ref()
            .unwrap()
            .update(cx, |view, _| {
                view.sheet.eligibility.set(
                    flea::ui_logic_settings_pages::palette::Eligibility::LIST_BUSY,
                    true,
                );
            });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("g r i d");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none());
        assert_eq!(shell.view, crate::window::startup::View::Grid);
    });
}
