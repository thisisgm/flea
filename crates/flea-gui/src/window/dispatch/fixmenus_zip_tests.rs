//! Zip flash-probe lifecycle through the mounted window: cursor silence, menu wait, and retry after failure.
use super::super::{
    menus_tests::{actions, deliver, entry, settle},
    test_shell::{land, open_root, sent},
};
use crate::{state::Shell, window::u07_tests::read};
use gpui::{Entity, TestAppContext, VisualTestContext};

const FILE: u32 = 0o100644;
const ISO_ANSWER: &str = r#"{"t":"flashimage","path":"/files/archive-iso.zip","kind":"zip","bytes":1024,"unpacked":4096,"known":true,"member":"archive-iso.iso"}"#;
const EMPTY_ANSWER: &str = r#"{"t":"flashimage","path":"/files/archive-iso.zip","kind":"","bytes":0,"unpacked":0,"known":false,"member":""}"#;

fn zip_asks() -> Vec<String> {
    sent()
        .into_iter()
        .filter(|line| line.contains(r#""c":"flashimage""#))
        .collect()
}

fn ask(name: &str) -> [String; 1] {
    [format!(r#"{{"c":"flashimage","path":"/files/{name}"}}"#)]
}

fn open_pointer_menu(shell: &Entity<Shell>, cx: &mut VisualTestContext, row: usize) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.begin_menu_kept(
                0,
                Some(row),
                (300., 80.),
                (false, None, false, true),
                window,
                cx,
            );
        })
    });
    cx.run_until_parked();
}

#[gpui::test]
fn zip_probe_moving_over_fifty_zips_sends_no_flashimage_requests(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let rows: Vec<_> = (0..55)
        .map(|i| entry(&format!("zip-{i:02}.zip"), FILE))
        .collect();
    land(&shell, &mut cx, "/files", rows, 1);
    settle(&mut cx);
    for _ in 0..50 {
        cx.simulate_keystrokes("down");
    }
    settle(&mut cx);
    assert!(
        zip_asks().is_empty(),
        "moving over 50 zips must send no flashimage requests"
    );
    // Opening a pointer menu on a zip holds drawing until flashimage arrives, so Flash to drive never jumps in.
    open_pointer_menu(&shell, &mut cx, 50);
    assert_eq!(zip_asks(), ask("zip-50.zip"));
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    deliver(
        &shell,
        &mut cx,
        &ISO_ANSWER.replace("archive-iso.zip", "zip-50.zip"),
    );
    cx.run_until_parked();
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert!(actions(&shell, &mut cx)
        .iter()
        .any(|row| row == "flashDrive"));
    cx.simulate_keystrokes("escape");
    settle(&mut cx);
    // An answer after the wait is over leaves the drawn menu alone; the next open has it.
    open_pointer_menu(&shell, &mut cx, 49);
    cx.advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    deliver(
        &shell,
        &mut cx,
        &ISO_ANSWER.replace("archive-iso.zip", "zip-49.zip"),
    );
    cx.run_until_parked();
    assert!(!actions(&shell, &mut cx)
        .iter()
        .any(|row| row == "flashDrive"));
    cx.simulate_keystrokes("escape");
    settle(&mut cx);
    open_pointer_menu(&shell, &mut cx, 49);
    assert!(actions(&shell, &mut cx)
        .iter()
        .any(|row| row == "flashDrive"));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zip_probe_failed_or_timed_out_answer_is_not_cached_and_retries_on_reopen(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![entry("archive-iso.zip", FILE)],
        1,
    );
    settle(&mut cx);
    sent();

    // First open while server is down: probe times out and answers empty.
    open_pointer_menu(&shell, &mut cx, 0);
    assert_eq!(zip_asks(), ask("archive-iso.zip"));
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    deliver(&shell, &mut cx, EMPTY_ANSWER);
    cx.run_until_parked();
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert!(
        !actions(&shell, &mut cx)
            .iter()
            .any(|row| row == "flashDrive"),
        "failed look does not offer Flash to drive"
    );
    cx.simulate_keystrokes("escape");
    settle(&mut cx);

    // Server recovers: reopening the menu on the same zip must retry, not serve a cached negative.
    open_pointer_menu(&shell, &mut cx, 0);
    assert_eq!(
        zip_asks(),
        ask("archive-iso.zip"),
        "reopening after a failed look must ask again"
    );
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    deliver(&shell, &mut cx, ISO_ANSWER);
    cx.run_until_parked();
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert!(
        actions(&shell, &mut cx)
            .iter()
            .any(|row| row == "flashDrive"),
        "retried probe offers Flash to drive once server recovers"
    );
    cx.simulate_keystrokes("escape");
    settle(&mut cx);

    // Positive answer is still cached when the unchanged zip reopens.
    open_pointer_menu(&shell, &mut cx, 0);
    assert!(
        zip_asks().is_empty(),
        "a proven positive zip probe is not asked again on reopen"
    );
    assert!(actions(&shell, &mut cx)
        .iter()
        .any(|row| row == "flashDrive"));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zip_probe_dropped_without_answer_retries_on_reopen(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![entry("archive-iso.zip", FILE), entry("other.iso", FILE)],
        1,
    );
    settle(&mut cx);
    sent();

    // First open queues a zip probe, but another flashimage request replaces it so no answer arrives for this zip.
    open_pointer_menu(&shell, &mut cx, 0);
    assert_eq!(zip_asks(), ask("archive-iso.zip"));
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    deliver(
        &shell,
        &mut cx,
        r#"{"t":"flashimage","path":"/files/other.iso","kind":"iso","bytes":1024,"unpacked":1024,"known":true,"member":""}"#,
    );
    cx.advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert!(!actions(&shell, &mut cx)
        .iter()
        .any(|row| row == "flashDrive"));
    cx.simulate_keystrokes("escape");
    settle(&mut cx);

    // Reopening the menu must retry instead of sticking on the unanswered probe.
    open_pointer_menu(&shell, &mut cx, 0);
    assert_eq!(
        zip_asks(),
        ask("archive-iso.zip"),
        "reopening after a dropped probe must send flashimage again"
    );
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    deliver(&shell, &mut cx, ISO_ANSWER);
    cx.run_until_parked();
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert!(actions(&shell, &mut cx)
        .iter()
        .any(|row| row == "flashDrive"));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zip_probe_marked_zip_releases_wait_when_cursor_is_on_another_row(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![entry("marked.zip", FILE), entry("notes.txt", FILE)],
        1,
    );
    settle(&mut cx);
    sent();

    // Mark the zip (row 0), then open the menu with the cursor on notes.txt (row 1).
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![0];
    });
    open_pointer_menu(&shell, &mut cx, 1);
    assert_eq!(zip_asks(), ask("marked.zip"));
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");

    // Once marked.zip answers, the menu wait releases immediately without waiting out the fallback timer.
    deliver(
        &shell,
        &mut cx,
        &ISO_ANSWER.replace("archive-iso.zip", "marked.zip"),
    );
    cx.run_until_parked();
    assert_eq!(
        read(&shell, &mut cx, "contextMenuVisible", &[]),
        "true",
        "menu must draw as soon as the marked zip probe answers"
    );
    assert!(
        shell.read_with(&cx, |shell, _| !shell.menu.zip_waiting
            && shell.menu.context.flash_zip_member.is_empty()),
        "wait clears without assigning marked.zip's member to notes.txt"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zip_probe_flash_view_override_clears_pending_and_retries(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![entry("archive-iso.zip", FILE), entry("other.iso", FILE)],
        1,
    );
    settle(&mut cx);
    sent();

    // Open menu on zip (probe pending), then Flash view sends flashimage for a different path.
    open_pointer_menu(&shell, &mut cx, 0);
    assert_eq!(zip_asks(), ask("archive-iso.zip"));
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let effects = shell
                .operations
                .archive
                .flash
                .open_with_image("/files/other.iso");
            shell.archive_effects(0, effects, window, cx);
        });
    });
    cx.run_until_parked();
    assert!(
        shell.read_with(&cx, |shell, _| !shell.menu.zip_waiting),
        "Flash view override releases pending menu zip wait"
    );
    cx.simulate_keystrokes("escape");
    settle(&mut cx);
    sent();

    // Reopening the menu on the zip retries cleanly.
    open_pointer_menu(&shell, &mut cx, 0);
    assert_eq!(
        zip_asks(),
        ask("archive-iso.zip"),
        "reopening after Flash override must send flashimage again"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
