//! Loop 4 keyboard, focus, repeat, timeout, blur, grid override, and command palette regressions.
use crate::{
    state::Shell,
    window::{
        dispatch::test_shell::{land, open_root, row, sent},
        lifecycle::Phase,
        startup::View,
    },
};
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

fn send(shell: &Entity<Shell>, cx: &mut VisualTestContext, event: KeyDownEvent) {
    shell.update_in(cx, |shell, window, cx| shell.key(&event, window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn held_d_delete_and_enter_do_not_repeat_while_j_moves_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    // First d arms dd; held repeat d must neither trash nor disarm; fresh second d trashes.
    send(
        &shell,
        &mut cx,
        press("d", Some("d"), Some("d"), Modifiers::none(), false),
    );
    assert!(sent().iter().all(|l| !l.contains("\"trash\"")));
    assert!(shell.read_with(&cx, |s, _| s.operations.fileops.armed_at() > 0));
    send(
        &shell,
        &mut cx,
        press("d", Some("d"), Some("d"), Modifiers::none(), true),
    );
    assert!(
        sent().iter().all(|l| !l.contains("\"trash\"")),
        "held d must not confirm dd"
    );
    assert!(shell.read_with(&cx, |s, _| s.operations.fileops.armed_at() > 0));
    send(
        &shell,
        &mut cx,
        press("d", Some("d"), Some("d"), Modifiers::none(), false),
    );
    assert!(
        sent().iter().any(|l| l.contains("\"trash\"")),
        "fresh second d confirms dd"
    );

    // Held Delete and held Enter must not fire.
    send(
        &shell,
        &mut cx,
        press("delete", None, None, Modifiers::none(), true),
    );
    assert!(
        sent().iter().all(|l| !l.contains("\"trash\"")),
        "held Delete must not trash"
    );
    send(
        &shell,
        &mut cx,
        press("enter", None, None, Modifiers::none(), true),
    );
    assert!(sent().is_empty(), "held Enter must not open");

    // Held navigation keys (j/k) continue repeating smoothly.
    shell.update(&mut cx, |s, _| s.panes[0].as_mut().unwrap().pane.cursor = 0);
    send(
        &shell,
        &mut cx,
        press("j", Some("j"), Some("j"), Modifiers::none(), true),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.cursor),
        1
    );
}

#[gpui::test]
fn held_vim_pairs_stay_armed_and_expire_after_timeout(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "vim");
    for (ch, arm) in [
        ("d", "cutArm"),
        ("y", "copyArm"),
        ("p", "pasteArm"),
        ("g", "cursorFirstArm"),
    ] {
        shell.update(&mut cx, |s, _| s.keyboard.disarm());
        send(
            &shell,
            &mut cx,
            press(ch, Some(ch), Some(ch), Modifiers::none(), false),
        );
        assert_eq!(
            shell.read_with(&cx, |s, _| s.keyboard.pending().map(|(a, _)| a)),
            Some(arm)
        );
        send(
            &shell,
            &mut cx,
            press(ch, Some(ch), Some(ch), Modifiers::none(), true),
        );
        assert_eq!(
            shell.read_with(&cx, |s, _| s.keyboard.pending().map(|(a, _)| a)),
            Some(arm),
            "held {ch} must not complete vim pair"
        );
    }
    // Expire the armed pair past TIMEOUT_MS (1500 ms).
    let now = shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.now());
    assert!(shell.read_with(&cx, |s, _| s.keyboard.pending_at(now + 1500).is_none()));
}

#[gpui::test]
fn held_escape_in_listing_does_not_clear_marks(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update(&mut cx, |s, _| {
        *s.panes[0].as_mut().unwrap().selected = vec![2]
    });
    // Open filter, type 'n', then close with fresh Escape; held repeat Escape must keep marks.
    send(
        &shell,
        &mut cx,
        press("/", Some("/"), Some("/"), Modifiers::none(), false),
    );
    send(
        &shell,
        &mut cx,
        press("n", Some("n"), Some("n"), Modifiers::none(), false),
    );
    send(
        &shell,
        &mut cx,
        press("escape", None, None, Modifiers::none(), false),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.clone()),
        vec![2]
    );
    send(
        &shell,
        &mut cx,
        press("escape", None, None, Modifiers::none(), true),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.clone()),
        vec![2],
        "held Escape must not clear marks after closing filter"
    );
}

#[gpui::test]
fn ctrl_q_requires_exact_control_modifier_so_ctrl_shift_q_runs_custom_binding(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update(&mut cx, |s, cx| {
        super::user_keys::test_fixture::seed(s, cx);
        s.user_keys.facts.keys =
            flea::keys::user::parse("[[ctrlshift]]\nkey = \"Q\"\naction = \"selectAll\"\n");
        s.user_keys.resolve("default");
    });
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        ..Default::default()
    };
    send(
        &shell,
        &mut cx,
        press("q", None, Some("q"), ctrl_shift, false),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.lifecycle.phase()),
        Phase::Open
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.len()),
        3
    );

    let ctrl_alt = Modifiers {
        control: true,
        alt: true,
        ..Default::default()
    };
    send(
        &shell,
        &mut cx,
        press("q", None, Some("q"), ctrl_alt, false),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.lifecycle.phase()),
        Phase::Open
    );

    // Held plain Ctrl+Q does not close; fresh plain Ctrl+Q closes.
    send(
        &shell,
        &mut cx,
        press("q", None, Some("q"), Modifiers::control(), true),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.lifecycle.phase()),
        Phase::Open
    );
    send(
        &shell,
        &mut cx,
        press("q", None, Some("q"), Modifiers::control(), false),
    );
    assert_ne!(
        shell.read_with(&cx, |s, _| s.lifecycle.phase()),
        Phase::Open
    );
}

#[gpui::test]
fn window_blur_disarms_trash_arm_and_vim_sequence(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    cx.update(|window, _| window.activate_window());
    send(
        &shell,
        &mut cx,
        press("d", Some("d"), Some("d"), Modifiers::none(), false),
    );
    assert!(shell.read_with(&cx, |s, _| s.operations.fileops.armed_at() > 0));
    cx.deactivate_window();
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(&cx, |s, _| s.operations.fileops.armed_at()),
        0
    );
    send(
        &shell,
        &mut cx,
        press("d", Some("d"), Some("d"), Modifiers::none(), false),
    );
    assert!(
        sent().iter().all(|l| !l.contains("\"trash\"")),
        "blur must disarm dd"
    );

    let (vim, mut vcx) = ready(&mut cx, "vim");
    vcx.update(|window, _| window.activate_window());
    send(
        &vim,
        &mut vcx,
        press("d", Some("d"), Some("d"), Modifiers::none(), false),
    );
    assert!(vim.read_with(&vcx, |s, _| s.keyboard.pending().is_some()));
    vcx.deactivate_window();
    vcx.run_until_parked();
    assert!(vim.read_with(&vcx, |s, _| s.keyboard.pending().is_none()));
}

#[gpui::test]
fn grid_h_l_works_on_nonlatin_layout_and_respects_user_override(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update_in(&mut cx, |s, window, cx| {
        s.set_view(View::Grid, window, cx);
        s.panes[0].as_mut().unwrap().pane.cursor = 1;
    });
    cx.run_until_parked_with_frame();
    // Russian layout: physical 'h' emits 'р', physical 'l' emits 'д'.
    let ru_h = press("h", Some("р"), Some("h"), Modifiers::none(), false);
    let ru_l = press("l", Some("д"), Some("l"), Modifiers::none(), false);
    shell.update_in(&mut cx, |s, window, _| {
        assert_eq!(
            s.grid_sideways(&ru_h, window.modifiers(), false),
            Some("cursorLeft")
        );
        assert_eq!(
            s.grid_sideways(&ru_l, window.modifiers(), false),
            Some("cursorRight")
        );
    });
    send(&shell, &mut cx, ru_h.clone());
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.cursor),
        0
    );
    send(&shell, &mut cx, ru_l);
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.cursor),
        1
    );

    // User override removing 'h' (replaces = "parent") must take precedence over grid_sideways.
    shell.update(&mut cx, |s, cx| {
        super::user_keys::test_fixture::seed(s, cx);
        s.user_keys.facts.keys = flea::keys::user::parse(
            "[[text]]\nkey = \"h\"\naction = \"none\"\nreplaces = \"parent\"\n",
        );
        s.user_keys.resolve("default");
    });
    send(
        &shell,
        &mut cx,
        press("h", Some("h"), Some("h"), Modifiers::none(), false),
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.cursor),
        1,
        "removed h must not move left in Grid view"
    );
}

#[gpui::test]
fn command_palette_executes_key_only_and_non_default_actions(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update_in(&mut cx, |s, window, cx| {
        s.settings_host_action("selectAll", window, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.len()),
        3
    );

    // newFile is unbound in the default preset but valid in Command Palette.
    shell.update_in(&mut cx, |s, window, cx| {
        s.settings_host_action("newFile", window, cx)
    });
    cx.run_until_parked();
    assert!(
        shell.read_with(&cx, |s, _| s.overlay.is_some()),
        "Command Palette must execute actions absent from the default preset"
    );
}

#[path = "loop4_focus_tests.rs"]
mod focus;

#[path = "loop4_refresh_tests.rs"]
mod refresh;

#[path = "loop4_refresh_r3_tests.rs"]
mod refresh_r3;

#[path = "loop4_refresh_r4_tests.rs"]
mod refresh_r4;

#[path = "loop4_rail_r18_tests.rs"]
mod rail_r18;
