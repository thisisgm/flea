//! Loop 4 R3 regressions: filter held Ctrl+X, sidebar held repeats, palette from sidebar, and Trash overrides.
use crate::{
    backend::Event as BackendEvent,
    state::Shell,
    window::{
        dispatch::test_shell::{land, open_root, row, sent},
        startup::View,
    },
};
use gpui::Platform as _;
use gpui::{Entity, KeyDownEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext};

fn ready(cx: &mut TestAppContext, preset: &str) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_root(cx, preset);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            row("alpha", true),
            row("beta", true),
            row("notes.txt", false),
        ],
        1,
    );
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.cursor = 2;
    });
    let _ = sent();
    (shell, cx)
}

fn press(
    key: &str,
    typed: Option<&str>,
    us: Option<&str>,
    modifiers: Modifiers,
    is_held: bool,
) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            key_char: typed.map(Into::into),
            us_key: us.map(Into::into),
            is_keypad: false,
            modifiers,
        },
        is_held,
        prefer_character_input: false,
    }
}

#[gpui::test]
fn filter_held_ctrl_x_repeat_stays_in_editor_and_does_not_cut_files(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("/", Some("/"), Some("/"), Modifiers::none(), false),
            window,
            cx,
        );
        s.filter_update(0, |filter, pane| filter.typed("alpha beta", pane), cx);
        let mut entry = s.panes[0].as_ref().unwrap().filter.owner.entry.borrow_mut();
        entry.move_to(6);
        entry.select_to(10);
    });
    let _ = sent();

    // First Ctrl+X cuts selected filter text.
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("x", None, Some("x"), Modifiers::control(), false),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|i| i.text())
            .as_deref(),
        Some("beta")
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .entry
            .borrow()
            .text
            .clone()),
        "alpha "
    );

    // Held Ctrl+X repeat must stay inside the filter editor and must not cut files.
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("x", None, Some("x"), Modifiers::control(), true),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .typing()),
        "held Ctrl+X repeat must keep filter editor active"
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .entry
            .borrow()
            .text
            .clone()),
        "alpha "
    );
    assert!(
        sent()
            .iter()
            .all(|line| !line.contains(r#""c":"clipSet","op":"cut""#)),
        "held Ctrl+X repeat in filter must not cut listing files"
    );
}

#[gpui::test]
fn sidebar_focused_held_tab_close_does_not_repeat(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("t", Some("t"), Some("t"), Modifiers::none(), false),
            window,
            cx,
        );
        s.keyboard.context = flea::keys::Context::Rail;
    });
    cx.run_until_parked();
    assert_eq!(shell.read_with(&cx, |s, _| s.strip.tabs[0].count()), 2);

    // Held Ctrl+W while sidebar has focus must not close tabs.
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("w", None, Some("w"), Modifiers::control(), true),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(&cx, |s, _| s.strip.tabs[0].count()),
        2,
        "held Ctrl+W in sidebar must not close tabs"
    );

    // Fresh Ctrl+W still closes the active tab.
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("w", None, Some("w"), Modifiers::control(), false),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(shell.read_with(&cx, |s, _| s.strip.tabs[0].count()), 1);
}

#[gpui::test]
fn command_palette_from_sidebar_runs_views_and_redo(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");

    // Shared-key listing actions (selectAll) and listing-only actions (redo) from
    // Command Palette while sidebar is focused must run cleanly and keep rail context
    // only while GPUI focus stays on the rail.
    shell.update_in(&mut cx, |s, window, cx| {
        let rail = s.dual_focus.rail.clone();
        window.focus(&rail, cx);
        s.keyboard.context = flea::keys::Context::Rail;
        s.settings_host_action("selectAll", window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.len()),
        3,
        "Command Palette selectAll from sidebar must select all listing rows"
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.keyboard.context),
        flea::keys::Context::Rail
    );

    let unavailable = shell.read_with(&cx, |s, _| {
        s.locale.catalog.tr("feedback.action.unavailable")
    });
    shell.update_in(&mut cx, |s, window, cx| {
        s.panes[0].as_mut().unwrap().status = "".into();
        s.keyboard.context = flea::keys::Context::Rail;
        s.settings_host_action("redo", window, cx);
    });
    cx.run_until_parked();
    assert_ne!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().status.to_string()),
        unavailable,
        "Command Palette redo from sidebar must not fail with unavailable"
    );

    // Rail-scoped palette actions (eject, addNetwork) must keep Rail context.
    shell.update_in(&mut cx, |s, window, cx| {
        let rail = s.dual_focus.rail.clone();
        window.focus(&rail, cx);
        s.keyboard.context = flea::keys::Context::Rail;
        s.settings_host_action("eject", window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(&cx, |s, _| s.keyboard.context),
        flea::keys::Context::Rail,
        "eject from sidebar palette must keep Rail context"
    );

    // Actions that move GPUI focus off the rail (filter) must leave context as Listing.
    shell.update_in(&mut cx, |s, window, cx| {
        let rail = s.dual_focus.rail.clone();
        window.focus(&rail, cx);
        s.keyboard.context = flea::keys::Context::Rail;
        s.settings_host_action("filter", window, cx);
    });
    cx.run_until_parked();
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .typing()),
        "Command Palette filter from sidebar must open filter editor"
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.keyboard.context),
        flea::keys::Context::Listing,
        "filter moving focus off rail must not restore Rail context"
    );

    for (action, expected) in [
        ("viewGrid", View::Grid),
        ("viewColumns", View::Columns),
        ("viewList", View::List),
    ] {
        shell.update_in(&mut cx, |s, window, cx| {
            s.keyboard.context = flea::keys::Context::Rail;
            s.settings_host_action(action, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(shell.read_with(&cx, |s, _| s.view), expected, "{action}");
    }
}

#[gpui::test]
fn trash_view_honors_user_override_replacement_and_removal(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update_in(&mut cx, |s, window, cx| {
        s.mount_trash(window, cx);
        s.trash
            .as_ref()
            .unwrap()
            .pane
            .update(cx, |pane, _| pane.monitor_start = None);
        s.trash_action("openTrash", window, cx);
        let id = s.trash.as_ref().unwrap().pane.read(cx).view().request_id;
        s.receive(
            0,
            BackendEvent::TrashLine(format!(
                r#"{{"t":"trashbrowse","id":{id},"op":"list","ok":true,"total":2,"start":0,"rows":[{{"uri":"trash:///a.txt","original":"/files/a.txt","identity":"a","size":5}},{{"uri":"trash:///b.txt","original":"/files/b.txt","identity":"b","size":7}}]}}"#
            )),
            window,
            cx,
        );
        let summary = s.trash.as_ref().unwrap().pane.read(cx).view().request_id;
        s.receive(
            0,
            BackendEvent::TrashLine(format!(
                r#"{{"t":"trashbrowse","id":{summary},"op":"summary","ok":true,"bytes":12,"partial":false}}"#
            )),
            window,
            cx,
        );
        let focus = s.trash.as_ref().unwrap().pane.read(cx).focus.clone();
        window.focus(&focus, cx);
        super::user_keys::test_fixture::seed(s, cx);
        s.user_keys.facts.keys = flea::keys::user::parse(concat!(
            "[[text]]\nkey = \"j\"\naction = \"selectAll\"\nreplaces = \"cursorDown\"\n",
            "[[text]]\nkey = \"d\"\naction = \"none\"\nreplaces = \"trashArm\"\n",
        ));
        s.user_keys.resolve("default");
    });
    cx.run_until_parked();
    let _ = sent();

    // Replaced j runs selectAll instead of moving cursor down.
    shell.update_in(&mut cx, |s, window, cx| {
        assert!(s.trash_key(
            &press("j", Some("j"), Some("j"), Modifiers::none(), false),
            window,
            cx,
        ));
    });
    cx.run_until_parked();
    shell.read_with(&cx, |s, cx| {
        let view = s.trash.as_ref().unwrap().pane.read(cx).view();
        assert_eq!(view.cursor, 0, "replaced j must not run cursorDown");
    });
    assert!(
        sent().iter().any(|line| line.contains(r#""op":"select""#)),
        "replaced j must send Trash selectAll request"
    );

    // Removed d must not arm or delete Trash items even on double press.
    for _ in 0..2 {
        shell.update_in(&mut cx, |s, window, cx| {
            assert!(s.trash_key(
                &press("d", Some("d"), Some("d"), Modifiers::none(), false),
                window,
                cx,
            ));
        });
        cx.run_until_parked();
    }
    shell.read_with(&cx, |s, cx| {
        let view = s.trash.as_ref().unwrap().pane.read(cx).view();
        assert!(!view.arm.armed(), "removed d must not arm trash delete");
    });
    assert!(
        sent().iter().all(|line| !line.contains("\"delete\"")),
        "removed d must not send Trash delete"
    );
}
