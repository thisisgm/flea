//! The Tailnet section in a mounted window: its rows, when it asks, and what opening a machine does.
use super::{rail_activation_tests::*, rail_place_fixture::frame, tailnet_fixture::*};
use crate::state::Shell;
use flea::{
    ui_logic_plugin_settings::builtin::{AIRDROP, TAILSCALE},
    ui_logic_rail_places::rail::Square,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
const SHOWN: &str = r#"{"plugins":{"flea.tailscale":{"settings":{"showOffline":true}}}}"#;
const OFF: &str = r#"{"plugins":{"flea.tailscale":{"enabled":false}}}"#;

fn machines(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, Square)> {
    shell.read_with(cx, |s, cx| {
        let entries = s.rail.as_ref().unwrap().places.read(cx).entries();
        let rows = entries.iter().filter(|row| row.section == TAILSCALE);
        rows.map(|row| (row.label.clone(), row.square)).collect()
    })
}

fn headings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        let host = s.plugins.host.as_ref().unwrap().read(cx);
        let sections = super::rail::sections(host).into_iter();
        sections
            .map(|section| match section.heading {
                flea::ui_logic_rail_places::order::Heading::Plugin(title) => title,
                _ => String::new(),
            })
            .collect()
    })
}

fn said(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().status.to_string())
}

fn wait(tailnet: &mut Tailnet, time: Duration, cx: &mut VisualTestContext) {
    cx.advance_clock(time);
    tailnet.pump(cx);
    frame(cx);
}

fn timer(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, _| s.plugins.rail.timer.is_some())
}

#[gpui::test]
fn tailnet_section_lists_its_machines_with_a_square_each(cx: &mut TestAppContext) {
    let (tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    assert_eq!(headings(&shell, &mut cx), ["Tailnet"]);
    let rows = [
        ("nas".to_owned(), Square::On),
        ("tower".to_owned(), Square::On),
        ("laptop".to_owned(), Square::Off),
    ];
    assert_eq!(machines(&shell, &mut cx), rows);
    assert_eq!(tailnet.asked.len(), 1);
}

#[gpui::test]
fn tailnet_section_asks_each_minute_and_rests_while_the_window_is_inactive(
    cx: &mut TestAppContext,
) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    wait(&mut tailnet, MINUTE / 2, &mut cx);
    assert_eq!(tailnet.asked.len(), 1, "half a minute asks nothing");
    wait(&mut tailnet, MINUTE / 2, &mut cx);
    assert_eq!(tailnet.asked.len(), 2);
    shell.update(&mut cx, |s, cx| s.plugin_rail_focus(false, cx));
    assert!(!timer(&shell, &mut cx));
    wait(&mut tailnet, MINUTE * 5, &mut cx);
    assert_eq!(tailnet.asked.len(), 2);
    shell.update(&mut cx, |s, cx| s.plugin_rail_focus(true, cx));
    tailnet.pump(&mut cx);
    assert_eq!(tailnet.asked.len(), 3, "a stale section is asked on return");
}

#[gpui::test]
fn tailnet_idle_section_arms_no_timer_until_a_setting_changes(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(IDLE, cx);
    assert_eq!(tailnet.asked.len(), 1);
    assert!(machines(&shell, &mut cx).is_empty());
    assert!(!timer(&shell, &mut cx), "an idle section arms no timer");
    wait(&mut tailnet, MINUTE * 10, &mut cx);
    shell.update(&mut cx, |s, cx| s.plugin_rail_focus(false, cx));
    shell.update(&mut cx, |s, cx| s.plugin_rail_focus(true, cx));
    tailnet.pump(&mut cx);
    assert_eq!(tailnet.asked.len(), 1, "neither time nor focus wakes it");

    tailnet.saved("set", AIRDROP, "{}", &mut cx);
    assert_eq!(
        tailnet.asked.len(),
        1,
        "another plugin's change is not its own"
    );

    tailnet.answer = MACHINES.into();
    tailnet.saved("set", TAILSCALE, SHOWN, &mut cx);
    assert_eq!(tailnet.asked.len(), 2);
    assert_eq!(machines(&shell, &mut cx).len(), 3);
    assert!(timer(&shell, &mut cx));
}

#[gpui::test]
fn tailnet_setting_change_refreshes_the_rows_at_once(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    tailnet.answer = IDLE.into();
    tailnet.saved("set", TAILSCALE, SHOWN, &mut cx);
    assert_eq!(tailnet.asked.len(), 2, "no wait for the next minute");
    assert!(machines(&shell, &mut cx).is_empty());
    assert!(!timer(&shell, &mut cx));
}

#[gpui::test]
fn tailnet_switched_off_drops_its_rows_and_facts_and_back_on_asks_again(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    tailnet.saved("disable", TAILSCALE, OFF, &mut cx);
    assert!(machines(&shell, &mut cx).is_empty());
    assert!(shell.read_with(&cx, |s, _| s.plugins.tailnet.is_empty()));
    assert!(!timer(&shell, &mut cx));
    let before = tailnet.asked.len();
    wait(&mut tailnet, MINUTE * 5, &mut cx);
    assert_eq!(
        tailnet.asked.len(),
        before,
        "a plugin that is off asks nothing"
    );
    tailnet.saved("enable", TAILSCALE, "{}", &mut cx);
    assert_eq!(tailnet.asked.len(), before + 1);
    assert_eq!(machines(&shell, &mut cx).len(), 3);
}

#[gpui::test]
fn tailnet_answer_to_an_older_question_changes_nothing(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    tailnet.hold = true;
    wait(&mut tailnet, MINUTE, &mut cx);
    tailnet.saved("set", TAILSCALE, SHOWN, &mut cx);
    let (old, new) = (tailnet.asked[1], tailnet.asked[2]);
    tailnet.reply(new, IDLE);
    tailnet.reply(old, MACHINES);
    tailnet.pump(&mut cx);
    frame(&mut cx);
    assert!(
        machines(&shell, &mut cx).is_empty(),
        "the hidden section stays hidden"
    );
    assert!(shell.read_with(&cx, |s, _| s.plugins.tailnet.is_empty()));
}

/// The section was hidden when the question left, and shown again before its answer came back.
#[gpui::test]
fn tailnet_idle_answer_from_before_a_setting_change_does_not_silence_the_section(
    cx: &mut TestAppContext,
) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    tailnet.hold = true;
    wait(&mut tailnet, MINUTE, &mut cx);
    let old = *tailnet.asked.last().unwrap();
    tailnet.saved("set", TAILSCALE, SHOWN, &mut cx);
    let new = *tailnet.asked.last().unwrap();
    assert_ne!(old, new, "the change asks at once");
    tailnet.reply(old, IDLE);
    tailnet.pump(&mut cx);
    frame(&mut cx);
    assert_eq!(
        machines(&shell, &mut cx).len(),
        3,
        "the old answer hides nothing"
    );
    assert!(timer(&shell, &mut cx));
    tailnet.hold = false;
    wait(&mut tailnet, MINUTE, &mut cx);
    assert_eq!(tailnet.asked.len(), 4, "and the section is still asked");
}

#[gpui::test]
fn tailnet_offline_machine_says_so_and_starts_no_mount(cx: &mut TestAppContext) {
    let (tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    press_key(&shell, "laptop", "enter", &mut cx);
    assert_eq!(said(&shell, &mut cx), "laptop is offline on your Tailnet.");
    assert!(
        on_rail(&shell, &mut cx),
        "nothing opened, so the rail keeps the keys"
    );
    click(&shell, "laptop", &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), "/files");
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
}

#[gpui::test]
fn tailnet_online_machine_mounts_verified_and_hands_the_keyboard_to_the_list(
    cx: &mut TestAppContext,
) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    press_key(&shell, "nas", "enter", &mut cx);
    tailnet.pump(&mut cx);
    let started = tailnet.mounting();
    let line = started.last().expect("a mount started");
    assert_eq!(line[..3], ["timeout", "--", "35"]);
    assert!(line[3].ends_with("flea-gio-auth"), "{line:?}");
    assert_eq!(
        line[4..],
        [
            "--tailnet-identity",
            "nas.tail.ts.net (100.64.0.7)",
            "--tailnet-identity",
            "nas.tail.ts.net (fd7a:115c:a1e0::7)",
            "sftp://gm@nas.tail.ts.net/",
        ]
    );
    tailnet.mounts.answer("timeout", "", &mut cx);
    let info = format!("local path: {REMOTE}\n");
    tailnet.mounts.answer("info", &info, &mut cx);
    frame(&mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert!(!on_rail(&shell, &mut cx), "the list takes the keyboard");
}

#[gpui::test]
fn tailnet_smb_machine_mounts_with_no_identity(cx: &mut TestAppContext) {
    let (tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    press_key(&shell, "tower", "enter", &mut cx);
    let started = tailnet.mounting();
    let line = started.last().expect("a mount started");
    assert_eq!(
        line[..],
        [
            "gio",
            "mount",
            "--anonymous",
            "--",
            "smb://tower.tail.ts.net/"
        ]
    );
}

/// The trust belongs to the row, never to an address someone typed or saved, even the same one.
#[gpui::test]
fn tailnet_address_opened_as_a_plain_remote_place_vouches_for_nothing(cx: &mut TestAppContext) {
    let (tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    let entry = flea::ui_logic_rail_places::rail::RailEntry {
        label: "nas".into(),
        path: "sftp://gm@nas.tail.ts.net/".into(),
        ..Default::default()
    };
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.favourite_remote_activate(0, &entry, window, cx)
        })
    });
    cx.run_until_parked();
    let started = tailnet.mounting();
    let line = started.last().expect("a mount started");
    assert_eq!(
        line[..],
        ["gio", "mount", "--", "sftp://gm@nas.tail.ts.net/"]
    );
}
