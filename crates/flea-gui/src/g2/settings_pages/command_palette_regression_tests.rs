//! Regression tests for Command Palette empty-folder actions, canonical chords, and live clipboard refresh.
use super::{
    command_palette_tests::shell_with_files,
    sheet::{Sheet, Sources},
    tests::english,
};
use crate::{backend::Backend, g2::file_ops::model::Dialog, state::Shell};
use flea::{
    i18n::{I18n, Paths},
    keys::PRESETS,
    ui_logic_settings_pages::{
        palette::Eligibility,
        sheet::{Decision, MenuEntry},
        Text,
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{path::Path, sync::Arc};

#[test]
fn command_palette_uses_action_label_keys_in_translated_catalogs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let paths = Paths {
        omarchy: root.join("src/i18n/fixtures/standalone"),
        language_file: root.join("src/i18n/fixtures/standalone/language"),
        catalogs: vec![root.join("i18n")],
    };
    let sources = Sources {
        menus: vec![MenuEntry {
            label: Text::Key("menu.row.make_executable"),
            action: "makeExecutable".into(),
            ..MenuEntry::default()
        }],
        ..Sources::default()
    };
    let mut missing_matches = Vec::new();
    for (language, menu_search) in [
        ("ar", Some(("جعله", "makeExecutable"))),
        ("ur", Some(("اس کے لحاظ سے", "sort"))),
        ("de", None),
    ] {
        let session = vec![("LANG".into(), language.into())];
        let catalog = I18n::load_with_session(paths.clone(), session);
        assert_eq!(catalog.language(), language);
        let mut sheet = Sheet::new_palette(
            PRESETS[0],
            Arc::new(catalog),
            sources.clone(),
            Eligibility::all_available(),
        );
        for (action, key) in [
            ("makeExecutable", "palette.action.make_executable"),
            ("sort", "palette.action.sort"),
            ("sortDefault", "palette.action.sort_default"),
        ] {
            let row = sheet
                .ranked
                .iter()
                .find(|row| row.action == action || row.menu_action == action)
                .unwrap_or_else(|| panic!("{language}: missing palette action {action}"));
            assert_eq!(row.label.key(), Some(key), "{language}: {action}");
        }
        let Some((query, action)) = menu_search else {
            continue;
        };
        sheet.query_changed(query.into());
        if !sheet
            .ranked
            .iter()
            .any(|row| row.action == action || row.menu_action == action)
        {
            missing_matches.push((language, action));
        }
    }
    assert!(
        missing_matches.is_empty(),
        "menu wording missed {missing_matches:?}"
    );
}

fn dialog_on_pane(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Dialog> {
    shell.read_with(cx, |shell, cx| {
        shell
            .operation_view(0)
            .and_then(|view| view.read(cx).model.dialog.clone())
    })
}

fn paste_state(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (bool, String) {
    shell.read_with(cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let row = sheet
            .ranked
            .iter()
            .find(|r| r.action == "paste")
            .expect("Paste row must exist in Command Palette");
        (row.disabled, row.reason.resolve(&sheet.catalog))
    })
}

#[gpui::test]
fn command_palette_new_file_and_background_menu_work_in_empty_writable_folder(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, mut sent) = shell_with_files(&[], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();

    // Confirm the empty-folder precondition: writable, 0 rows, and newFile is in sources.menus.
    shell.read_with(&cx, |shell, cx| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.held.total, 0);
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert!(sheet.eligibility.has(Eligibility::DIR_WRITABLE));
        assert!(!sheet.eligibility.has(Eligibility::HAS_ROWS));
        assert!(
            sheet
                .sources
                .menus
                .iter()
                .any(|entry| entry.action == "newFile"),
            "empty writable folder background menu lists newFile"
        );
        // Empty-folder writable actions remain eligible in the palette.
        for action in ["newFile", "newFolder", "openTerminal"] {
            let row = sheet
                .ranked
                .iter()
                .find(|r| r.action == action || r.menu_action == action)
                .unwrap_or_else(|| panic!("missing empty-folder action {action}"));
            assert!(
                !row.disabled,
                "{action} must be enabled in empty writable folder"
            );
        }
    });

    // Search for New File and press Enter: the file-name prompt must open.
    cx.simulate_keystrokes("n e w space f i l e");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let row = &sheet.ranked[sheet.cursor];
        assert!(
            row.action == "newFile" || row.menu_action == "newFile",
            "expected New File highlighted, got action={} menu_action={}",
            row.action,
            row.menu_action
        );
        assert!(!row.disabled, "New File must be enabled");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        matches!(dialog_on_pane(&shell, &mut cx), Some(Dialog::NewFile { .. })),
        "New File from Command Palette in an empty writable folder must open the file-name prompt, got {:?}",
        dialog_on_pane(&shell, &mut cx)
    );

    // Dismiss the prompt, then confirm Decision::Menu also opens background menu actions in an empty folder.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(dialog_on_pane(&shell, &mut cx).is_none());
    let _ = sent();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.observe_operations(window, cx);
        shell.settings_sheet_decision(
            Decision::Menu {
                menu_action: "newFile".into(),
                leaf: String::new(),
            },
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        matches!(dialog_on_pane(&shell, &mut cx), Some(Dialog::NewFile { .. })),
        "background menu Decision::Menu in an empty writable folder must open New File prompt, got {:?}",
        dialog_on_pane(&shell, &mut cx)
    );
}

#[test]
fn command_palette_renders_canonical_chord_badges_and_matches_chord_queries() {
    let catalog = english();

    // 1. Print in the full Command Palette renders CTRL + P (never separate letters) and matches ctrl-p.
    for preset in PRESETS {
        let mut sheet = Sheet::new_palette(
            preset,
            catalog.clone(),
            Sources::default(),
            Eligibility::all_available(),
        );
        sheet.query_changed("ctrl-p".into());
        let idx = sheet
            .ranked
            .iter()
            .position(|r| r.action == "print")
            .unwrap_or_else(|| panic!("{preset}: Print must match ctrl-p query"));
        assert_eq!(sheet.ranked[idx].keys, "ctrl-p");
        assert_eq!(
            sheet.result_keys(idx),
            "CTRL + P",
            "{preset}: Print badge must render as CTRL + P, not separate letters"
        );
    }

    // 2. Chord-only menu actions (where presentation::key_for returns display text like Ctrl+A / Ctrl+T)
    // must keep canonical chords, render proper chord badges, and match canonical chord queries.
    let menu_sources = Sources {
        menus: vec![
            MenuEntry {
                label: Text::data("Print"),
                action: "print".into(),
                ..MenuEntry::default()
            },
            MenuEntry {
                label: Text::data("Select All"),
                action: "selectAll".into(),
                ..MenuEntry::default()
            },
            MenuEntry {
                label: Text::data("Open Terminal"),
                action: "openTerminal".into(),
                ..MenuEntry::default()
            },
            MenuEntry {
                label: Text::data("New Folder"),
                action: "newFolder".into(),
                ..MenuEntry::default()
            },
        ],
        ..Sources::default()
    };
    let mut sheet = Sheet::new_palette_deferred(
        "default",
        catalog,
        menu_sources,
        Eligibility::all_available(),
    );
    // Clear built-in sheet rows so every candidate shortcut comes through sheet_palette menu/off-sheet paths.
    sheet.rows.clear();
    sheet.rerank();

    for (action, canonical, badge) in [
        ("print", "ctrl-p", "CTRL + P"),
        ("selectAll", "ctrl-a", "CTRL + A"),
        ("openTerminal", "ctrl-t", "CTRL + T"),
        ("newFolder", "ctrl-shift-n", "CTRL + SHIFT + N"),
    ] {
        sheet.query_changed(canonical.into());
        let idx = sheet
            .ranked
            .iter()
            .position(|r| r.action == action || r.menu_action == action)
            .unwrap_or_else(|| {
                panic!("menu action {action} must match canonical query {canonical}")
            });
        assert_eq!(
            sheet.ranked[idx].keys, canonical,
            "{action} candidate must store canonical chord {canonical}"
        );
        assert_eq!(
            sheet.result_keys(idx),
            badge,
            "{action} badge must render {badge}, not separate letters"
        );
    }
}

#[gpui::test]
fn command_palette_refreshes_paste_eligibility_on_clipboard_change_preserving_selection_and_scroll(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&["alpha.txt", "beta.txt"], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();

    // Initially the clipboard is empty, so Paste is disabled.
    let (disabled, reason) = paste_state(&shell, &mut cx);
    assert!(
        disabled,
        "Paste must start disabled when clipboard is empty"
    );
    assert!(!reason.is_empty(), "disabled Paste must carry a reason");

    // Highlight a non-zero row and set a non-zero scroll position while the palette stays open.
    for _ in 0..5 {
        cx.simulate_keystrokes("down");
    }
    cx.run_until_parked();
    let (saved_action, saved_scroll) = shell.update_in(&mut cx, |shell, _, cx| {
        let view = shell.settings.sheet.as_ref().unwrap().clone();
        view.update(cx, |view, _| {
            view.sheet.scroll = 120.;
            let action = view.sheet.ranked[view.sheet.cursor].action.clone();
            assert!(!action.is_empty());
            (action, view.sheet.scroll)
        })
    });

    // Copy a file into the clipboard while the Command Palette remains open.
    let clip_line =
        r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/a.txt"],"token":"T1"}"#;
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(clip_line), window, cx);
    });
    cx.run_until_parked();

    // Paste must now be enabled while the open palette keeps the same highlighted row and scroll.
    let (disabled_after, reason_after) = paste_state(&shell, &mut cx);
    assert!(
        !disabled_after,
        "Paste must become enabled when clipboard receives copied files while palette is open"
    );
    assert!(
        reason_after.is_empty(),
        "enabled Paste must clear disabled reason, got: {reason_after}"
    );
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert_eq!(
            sheet.ranked[sheet.cursor].action, saved_action,
            "clipboard refresh must preserve the highlighted row"
        );
        assert_eq!(
            sheet.scroll, saved_scroll,
            "clipboard refresh must preserve scroll position"
        );
    });

    // Searching "paste" in the still-open palette ranks Paste as enabled.
    cx.simulate_keystrokes("p a s t e");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let row = sheet
            .ranked
            .iter()
            .find(|r| r.action == "paste")
            .expect("Paste must match search query");
        assert!(!row.disabled, "searched Paste row must be enabled");
    });
}
