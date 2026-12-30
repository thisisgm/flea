//! A peer chosen in the command palette runs the menu's own refresh and file check, under one capture.
use super::*;
use crate::g2::device_rail::bfx_net_tests::Root;
use flea::ui_logic_settings_pages::sheet::{self, Decision};
use std::time::{Duration, Instant};

fn offers(shell: &Shell, action: &str, peer: &str, cx: &gpui::App) -> Option<usize> {
    let view = shell.settings.sheet.as_ref().expect("the palette is open");
    view.read(cx).sheet.ranked.iter().position(|row| {
        matches!(sheet::dispatch(row), Decision::Menu { menu_action, leaf }
            if menu_action == action && leaf == peer)
    })
}

#[gpui::test]
fn a_taildrop_peer_chosen_in_the_palette_refreshes_then_validates(cx: &mut TestAppContext) {
    let root = Root::new();
    let command = root.script("tailscale", &format!("#!/bin/sh\nprintf '%s' '{READY}'\n"));
    let (shell, mut cx, mut lines, _) = warm(cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.retire_menu(window, cx);
        shell.open_palette(window, cx);
    });
    cx.run_until_parked();
    let id = shell.read_with(&cx, |shell, _| {
        shell.menu.captured.as_ref().expect("a capture").id
    });
    feed(
        &shell,
        &mut cx,
        0,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[32768]}}"#),
    );
    feed(
        &shell,
        &mut cx,
        0,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[]}}"#
        ),
    );
    drain(&mut lines);
    cx.simulate_keystrokes("o l d");
    shell.update(&mut cx, |shell, cx| {
        let view = shell.settings.sheet.clone().unwrap();
        let at = offers(shell, TAILSCALE, "old", cx).expect("the palette lists the peer");
        view.update(cx, |view, _| view.sheet.cursor = at);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        pending(&shell, &mut cx),
        "the choice waits for a fresh status instead of being refused"
    );
    // The palette's own facts may still be out; the choice asks again only once they are in.
    for _ in 0..2 {
        feed(
            &shell,
            &mut cx,
            0,
            &format!(
                r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"taildrop":{{"installed":true,"command":"{command}"}},"taildropSend":{{"installed":true,"command":"/fixture/send"}}}}}}"#
            ),
        );
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while shell.read_with(&cx, |shell, _| shell.menu.providers.sides[0].td_checking) {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "the status helper did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let sent = drain(&mut lines);
    let checks = with(&sent, "\"op\":\"validate\"");
    assert_eq!(checks.len(), 1, "{sent:?}");
    assert_eq!(
        flea::json::field_str(&checks[0], "action").as_deref(),
        Some("plugin-send:flea.tailscale:old")
    );
    assert_eq!(flea::json::field_usize(&checks[0], "id"), Some(id as usize));
}

fn looked(sent: &[String]) -> u64 {
    let asks = with(sent, "\"op\":\"peers\"");
    flea::json::field_usize(asks.last().expect("a new look"), "id").unwrap() as u64
}

// Each device answers from the address its name's length gives.
fn devices(id: u64, names: &[&str]) -> String {
    let rows: Vec<_> = names
        .iter()
        .map(|name| format!(r#"{{"name":"{name}","address":"10.0.0.{}"}}"#, name.len()))
        .collect();
    format!(
        r#"{{"t":"localsendpeers","id":{id},"peers":[{}],"reason":""}}"#,
        rows.join(",")
    )
}

#[gpui::test]
fn a_highlighted_device_that_leaves_never_hands_its_enter_to_the_next_one(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines, _, second) = peers_in_palette(cx);
    feed(&shell, &mut cx, 0, &devices(second, &["Alice", "Caroline"]));
    shell.read_with(&cx, |shell, cx| {
        assert!(offers(shell, "localsend", "ip:10.0.0.3", cx).is_none());
        assert!(offers(shell, "localsend", "ip:10.0.0.5", cx).is_some());
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let sent = drain(&mut lines);
    assert!(
        with(&sent, "\"op\":\"validate\"").is_empty() && with(&sent, "\"op\":\"send\"").is_empty(),
        "nothing goes to a device nobody chose: {sent:?}"
    );
    let next = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().expect("the palette stays");
        view.read(cx).sheet.ranked[view.read(cx).sheet.cursor]
            .menu_action
            .clone()
    });
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    let sent = drain(&mut lines);
    assert!(
        sent.iter().any(|line| line.contains(&next)),
        "Down highlights the row that took its place: {next} {sent:?}"
    );
}

fn peers_in_palette(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<Shell>,
    VisualTestContext,
    impl FnMut() -> Option<String> + use<>,
    u64,
    u64,
) {
    let (shell, mut cx, mut lines, _) = warm(cx);
    // An earlier menu found three devices; the palette opens after that look has aged, so it looks again.
    open(&shell, &mut cx, 0, &mut lines);
    let first = looked(&drain(&mut lines));
    let all = devices(first, &["Bob", "Alice", "Caroline"]);
    feed(&shell, &mut cx, 0, &all);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.retire_menu(window, cx);
        shell.menu.providers.sides[0].ls_asked_at_ms = Some(0);
        shell.open_palette(window, cx);
    });
    cx.run_until_parked();
    let id = shell.read_with(&cx, |shell, _| {
        shell.menu.captured.as_ref().expect("a capture").id
    });
    for (op, rest) in [
        ("snapshot", r#""kinds":[32768]"#),
        ("applications", r#""applications":[]"#),
    ] {
        let line = format!(r#"{{"t":"menuaction","id":{id},"op":"{op}","ok":true,{rest}}}"#);
        feed(&shell, &mut cx, 0, &line);
    }
    feed(&shell, &mut cx, 0, &facts(id));
    let second = looked(&drain(&mut lines));
    cx.simulate_keystrokes("l o c a l s e n d");
    shell.update(&mut cx, |shell, cx| {
        let at = offers(shell, "localsend", "ip:10.0.0.3", cx).expect("Bob is still listed");
        let view = shell.settings.sheet.clone().unwrap();
        view.update(cx, |view, _| view.sheet.cursor = at);
    });
    (shell, cx, lines, id, second)
}

fn pointer_release(cx: &mut TestAppContext, keep_bob: bool) {
    let (shell, mut cx, mut lines, id, second) = peers_in_palette(cx);
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, app| {
            window.refresh();
            window.draw(app);
        });
        cx.run_until_parked();
    };
    let bob = "palette-action-localsend:ip:10.0.0.3";
    let alice = "palette-action-localsend:ip:10.0.0.5";
    draw(&mut cx);
    let pos = cx.debug_bounds(bob).expect("Bob's rendered row").center();
    let mods = gpui::Modifiers::none();
    cx.simulate_mouse_move(pos, None, mods);
    cx.simulate_mouse_down(pos, gpui::MouseButton::Left, mods);
    cx.run_until_parked();
    assert!(with(&drain(&mut lines), "\"op\":\"send\"").is_empty());

    let names: &[_] = if keep_bob {
        &["Bob", "Alice", "Caroline"]
    } else {
        &["Alice", "Caroline"]
    };
    feed(&shell, &mut cx, 0, &devices(second, names));
    draw(&mut cx);
    let under_pointer = if keep_bob { bob } else { alice };
    assert!(cx.debug_bounds(under_pointer).unwrap().contains(&pos));
    cx.simulate_mouse_up(pos, gpui::MouseButton::Left, mods);
    cx.run_until_parked();

    let sent = drain(&mut lines);
    let validations = with(&sent, "\"op\":\"validate\"");
    for line in &validations {
        let action = flea::json::field_str(line, "action").unwrap();
        feed(
            &shell,
            &mut cx,
            0,
            &format!(
                r#"{{"t":"menuaction","op":"validate","ok":true,"id":{id},"action":"{action}","paths":["/files/notes.txt"]}}"#
            ),
        );
    }
    let sent = drain(&mut lines);
    let sends = with(&sent, "\"op\":\"send\"");
    if keep_bob {
        assert_eq!(sends.len(), 1, "{sent:?}");
        assert!(sends[0].contains("10.0.0.3"), "{sent:?}");
        assert_eq!(with(&sent, "\"op\":\"close\"").len(), 1, "{sent:?}");
    } else {
        assert!(
            validations.is_empty() && sends.is_empty(),
            "release redirected to Alice: {validations:?} {sends:?}"
        );
    }
}

#[gpui::test]
fn palette_press_on_bob_sends_to_bob_if_he_stays(cx: &mut TestAppContext) {
    pointer_release(cx, true);
}

#[gpui::test]
fn palette_press_on_bob_cannot_send_to_alice_if_he_leaves(cx: &mut TestAppContext) {
    pointer_release(cx, false);
}
