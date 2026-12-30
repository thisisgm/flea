//! A bound flashDrive key on a zip whose flashimage look answers after the menu snapshot (#870).
use super::super::{
    menus_tests::{deliver, entry, reply, settle},
    test_shell::{land, open_root, sent, set_cursor, status},
};
use super::expose_commands_e2e_tests::{bind, capture_id, snap};
use crate::state::Shell;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

const FILE: u32 = 0o100644;
const REFUSED: &str = "menu.refusal.unavailable";

fn look(member: &str) -> String {
    format!(
        r#"{{"t":"flashimage","path":"/files/a.zip","kind":"zip","bytes":1024,"unpacked":4096,"known":true,"member":"{member}"}}"#
    )
}

fn asked(lines: &[String]) -> bool {
    lines
        .iter()
        .any(|l| l.contains(r#""c":"flashimage""#) && l.contains("/files/a.zip"))
}

fn validated(lines: &[String]) -> bool {
    lines
        .iter()
        .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"flashDrive""#))
}

fn mount(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let rows = vec![entry("a.zip", FILE), entry("other.iso", FILE)];
    land(&shell, &mut cx, "/files", rows, 1);
    settle(&mut cx);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"F\"\naction = \"flashDrive\"\n",
    );
    set_cursor(&shell, &mut cx, 0);
    (shell, cx)
}

/// Presses the bound key and lets the snapshot win the race; the clock stays put, so the look is still out.
fn press_and_snapshot(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> u64 {
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-f");
    let lines = sent();
    assert!(
        asked(&lines),
        "the key press must look into the zip: {lines:?}"
    );
    let id = capture_id(shell, cx);
    snap(shell, cx, id, &FILE.to_string());
    cx.run_until_parked();
    let lines = sent();
    assert!(!validated(&lines), "no validate before the look: {lines:?}");
    assert_eq!(
        capture_id(shell, cx),
        id,
        "the snapshot must not refuse flashDrive while the zip look is out"
    );
    id
}

fn assert_refused(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let lines = sent();
    assert!(!validated(&lines), "a refusal sends no validate: {lines:?}");
    assert!(shell.read_with(cx, |s, _| s.menu.captured.is_none()
        && s.menu.pending.is_none()));
    let said = shell.read_with(cx, |s, _| s.locale.catalog.tr(REFUSED));
    assert_eq!(status(shell, cx), said);
}

#[gpui::test]
fn bound_flash_drive_waits_for_the_zip_look_then_validates_and_opens_flash(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = mount(cx);
    let id = press_and_snapshot(&shell, &mut cx);
    deliver(&shell, &mut cx, &look("a.iso"));
    cx.run_until_parked();
    let lines = sent();
    assert!(
        validated(&lines),
        "the look's answer must send validate: {lines:?}"
    );
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"flashDrive","paths":["/files/a.zip"]}}"#
        ),
    );
    let lines = sent();
    assert!(
        lines.iter().any(|l| l.contains(r#""c":"flashtargets""#)),
        "a validated flashDrive opens the Flash view, which asks for drives: {lines:?}"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_flash_drive_refuses_a_zip_without_a_disk_image(cx: &mut TestAppContext) {
    let (shell, mut cx) = mount(cx);
    press_and_snapshot(&shell, &mut cx);
    deliver(&shell, &mut cx, &look("readme.txt"));
    cx.run_until_parked();
    assert_refused(&shell, &mut cx);
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_flash_drive_refuses_when_the_zip_look_times_out(cx: &mut TestAppContext) {
    let (shell, mut cx) = mount(cx);
    press_and_snapshot(&shell, &mut cx);
    cx.advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert_refused(&shell, &mut cx);
    // The next press looks again instead of keeping the unanswered one.
    press_and_snapshot(&shell, &mut cx);
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_flash_drive_refuses_when_another_look_replaces_the_zip(cx: &mut TestAppContext) {
    let (shell, mut cx) = mount(cx);
    press_and_snapshot(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let flash = &mut shell.operations.archive.flash;
            let effects = flash.open_with_image("/files/other.iso");
            shell.archive_effects(0, effects, window, cx);
        });
    });
    cx.run_until_parked();
    assert_refused(&shell, &mut cx);
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}
