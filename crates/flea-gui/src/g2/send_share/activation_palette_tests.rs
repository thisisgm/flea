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
    let (shell, cx, mut lines, _) = warm(cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.retire_menu(window, cx);
        shell.open_palette(window, cx);
    });
    cx.run_until_parked();
    let id = shell.read_with(cx, |shell, _| {
        shell.menu.captured.as_ref().expect("a capture").id
    });
    feed(
        &shell,
        cx,
        0,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[32768]}}"#),
    );
    feed(
        &shell,
        cx,
        0,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[]}}"#
        ),
    );
    drain(&mut lines);
    cx.simulate_keystrokes("o l d");
    shell.update(cx, |shell, cx| {
        let view = shell.settings.sheet.clone().unwrap();
        let at = offers(shell, TAILSCALE, "old", cx).expect("the palette lists the peer");
        view.update(cx, |view, _| view.sheet.cursor = at);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        pending(&shell, cx),
        "the choice waits for a fresh status instead of being refused"
    );
    // The palette's own facts may still be out; the choice asks again only once they are in.
    for _ in 0..2 {
        feed(
            &shell,
            cx,
            0,
            &format!(
                r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"taildrop":{{"installed":true,"command":"{command}"}},"taildropSend":{{"installed":true,"command":"/fixture/send"}}}}}}"#
            ),
        );
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while shell.read_with(cx, |shell, _| shell.menu.providers.sides[0].td_checking) {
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
