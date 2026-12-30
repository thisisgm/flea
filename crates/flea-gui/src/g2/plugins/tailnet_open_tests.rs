//! Opening a Tailnet machine asks Tailscale about it first, so no trust rests on what the rows said minutes ago.
use super::{rail_activation_tests::*, rail_place_fixture::frame, tailnet_fixture::*};
use crate::{state::Shell, window::navigate::Step};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

const NAS: &str = "sftp://gm@nas.tail.ts.net/";
const STOPPED: &str = r#"{"op":"section","rows":[],"peers":[]}"#;
const UNREAD: &str = r#"{"op":"section","rows":[],"peers":[],"unread":true}"#;

fn nas_offline() -> String {
    let online = r#""os":"linux","online":true"#;
    assert_eq!(MACHINES.matches(online).count(), 1);
    MACHINES.replace(online, r#""os":"linux","online":false"#)
}

fn said(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().status.to_string())
}

fn claimed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, _| s.rail.as_ref().unwrap().focus_on_open.is_some())
}

/// A window that waits for Tailscale's word on nas, with the id of that question.
fn waiting(cx: &mut TestAppContext) -> (Tailnet, Entity<Shell>, u64, VisualTestContext) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    tailnet.hold = true;
    press_key(&shell, "nas", "enter", &mut cx);
    tailnet.pump(&mut cx);
    let asked = *tailnet.asked.last().unwrap();
    assert_eq!(tailnet.asked.len(), 2, "the open asks for itself");
    assert!(tailnet.mounting().is_empty(), "nothing mounts on old news");
    (tailnet, shell, asked, cx)
}

fn answer(tailnet: &mut Tailnet, id: u64, text: &str, cx: &mut VisualTestContext) {
    tailnet.reply(id, text);
    tailnet.pump(cx);
    frame(cx);
}

fn vouched(line: &[String]) -> bool {
    line.iter().any(|arg| arg == "--tailnet-identity")
}

#[gpui::test]
fn tailnet_open_vouches_for_a_machine_only_on_an_answer_asked_for_now(cx: &mut TestAppContext) {
    let (mut tailnet, _shell, asked, mut cx) = waiting(cx);
    answer(&mut tailnet, asked, MACHINES, &mut cx);
    let started = tailnet.mounting();
    assert_eq!(started.len(), 1);
    assert!(vouched(&started[0]), "{started:?}");
    assert_eq!(started[0].last().unwrap(), NAS);
}

/// The window slept while Tailscale stopped, and its rows still say online.
#[gpui::test]
fn tailnet_open_after_a_long_sleep_trusts_nothing_the_rows_remember(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    shell.update(&mut cx, |s, cx| s.plugin_rail_focus(false, cx));
    tailnet.hold = true;
    cx.advance_clock(Duration::from_secs(300));
    shell.update(&mut cx, |s, cx| s.plugin_rail_focus(true, cx));
    press_key(&shell, "nas", "enter", &mut cx);
    tailnet.pump(&mut cx);
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
    let asked = *tailnet.asked.last().unwrap();
    answer(&mut tailnet, asked, STOPPED, &mut cx);
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
    assert_eq!(said(&shell, &mut cx), "nas is offline on your Tailnet.");
}

fn went_offline(gone: &str, cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    answer(&mut tailnet, asked, gone, &mut cx);
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
    assert_eq!(said(&shell, &mut cx), "nas is offline on your Tailnet.");
    assert!(!claimed(&shell, &mut cx), "no landing is left to claim");
    assert!(on_rail(&shell, &mut cx));
    assert_eq!(place(&shell, 0, &mut cx), "/files");
}

#[gpui::test]
fn tailnet_machine_that_went_offline_says_so_and_keeps_the_rail(cx: &mut TestAppContext) {
    went_offline(&nas_offline(), cx);
}

#[gpui::test]
fn tailnet_machine_behind_a_stopped_tailscale_says_so_and_keeps_the_rail(cx: &mut TestAppContext) {
    went_offline(STOPPED, cx);
}

/// With no word from Tailscale a key ssh knows still opens the machine, and a new one is refused as anywhere else.
fn unvouched(tailnet: &Tailnet, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    assert_eq!(tailnet.mounting(), [["gio", "mount", "--", NAS]]);
    assert!(claimed(shell, cx), "the keyboard still lands with it");
}

#[gpui::test]
fn tailnet_open_on_an_unread_status_vouches_for_nothing(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    answer(&mut tailnet, asked, UNREAD, &mut cx);
    unvouched(&tailnet, &shell, &mut cx);
}

#[gpui::test]
fn tailnet_open_on_an_idle_answer_vouches_for_nothing(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    answer(&mut tailnet, asked, IDLE, &mut cx);
    unvouched(&tailnet, &shell, &mut cx);
}

#[gpui::test]
fn tailnet_open_on_a_refused_question_vouches_for_nothing(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    tailnet.send(format!(
        r#"{{"t":"pluginruntime","id":{asked},"plugin":"flea.tailscale","ok":false,"code":"busy","error":"busy"}}"#
    ));
    tailnet.pump(&mut cx);
    unvouched(&tailnet, &shell, &mut cx);
}

#[gpui::test]
fn tailnet_open_that_nothing_answers_vouches_for_nothing(cx: &mut TestAppContext) {
    let (tailnet, shell, _asked, mut cx) = waiting(cx);
    cx.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    unvouched(&tailnet, &shell, &mut cx);
}

/// The login changed while the question was out, so the answer is about another address.
#[gpui::test]
fn tailnet_answer_about_another_address_vouches_for_nothing(cx: &mut TestAppContext) {
    let (mut tailnet, _shell, asked, mut cx) = waiting(cx);
    answer(
        &mut tailnet,
        asked,
        &MACHINES.replace("gm@", "root@"),
        &mut cx,
    );
    assert_eq!(tailnet.mounting(), [["gio", "mount", "--", NAS]]);
}

#[gpui::test]
fn tailnet_open_ends_when_the_pane_is_sent_elsewhere_while_it_waits(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.user_step(0, Step::OpenPlace("/elsewhere".into()), window, cx)
                .unwrap();
        })
    });
    answer(&mut tailnet, asked, MACHINES, &mut cx);
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
    assert_eq!(place(&shell, 0, &mut cx), "/elsewhere");
    assert!(!claimed(&shell, &mut cx));
}

#[gpui::test]
fn tailnet_open_gives_way_to_a_newer_row(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    click(&shell, "tower", &mut cx);
    answer(&mut tailnet, asked, MACHINES, &mut cx);
    let started = tailnet.mounting();
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0].last().unwrap(), "smb://tower.tail.ts.net/");
}

#[gpui::test]
fn tailnet_open_gives_way_to_a_newer_row_that_opens_nothing(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    click(&shell, "laptop", &mut cx);
    answer(&mut tailnet, asked, MACHINES, &mut cx);
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
    assert_eq!(said(&shell, &mut cx), "laptop is offline on your Tailnet.");
}

#[gpui::test]
fn tailnet_machine_chosen_twice_mounts_once_on_the_newer_answer(cx: &mut TestAppContext) {
    let (mut tailnet, shell, first, mut cx) = waiting(cx);
    press_key(&shell, "nas", "enter", &mut cx);
    tailnet.pump(&mut cx);
    let second = *tailnet.asked.last().unwrap();
    assert_ne!(first, second);
    answer(&mut tailnet, first, MACHINES, &mut cx);
    assert!(
        tailnet.mounting().is_empty(),
        "the first question was dropped"
    );
    answer(&mut tailnet, second, MACHINES, &mut cx);
    assert_eq!(tailnet.mounting().len(), 1);
}

/// A NAS with SSH switched off: only the answer to this open knows it, so the row still says SFTP.
#[gpui::test]
fn tailnet_open_goes_over_smb_when_only_smb_answers(cx: &mut TestAppContext) {
    let (mut tailnet, shell, asked, mut cx) = waiting(cx);
    assert_eq!(
        tailnet.asked_opening,
        vec![None, Some("n1".into())],
        "the initial refresh omits opening and the automatic open sends the chosen machine id"
    );
    let alone = MACHINES.replacen('{', r#"{"smbAlone":"n1","#, 1);
    answer(&mut tailnet, asked, &alone, &mut cx);
    let started = tailnet.mounting();
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0].last().unwrap(), "smb://nas.tail.ts.net/");
    assert!(!vouched(&started[0]), "no ssh key to vouch for");
    assert!(claimed(&shell, &mut cx), "the keyboard still lands with it");
}

#[gpui::test]
fn tailnet_open_ignores_smb_news_about_another_machine(cx: &mut TestAppContext) {
    let (mut tailnet, _shell, asked, mut cx) = waiting(cx);
    let other = MACHINES.replacen('{', r#"{"smbAlone":"n9","#, 1);
    answer(&mut tailnet, asked, &other, &mut cx);
    assert_eq!(tailnet.mounting()[0].last().unwrap(), NAS);
}
