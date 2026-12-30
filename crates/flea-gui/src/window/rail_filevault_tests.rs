//! A FileVault partition is a locked row that says, in the footer, that Flea cannot unlock it, by every way in.
use super::*;
use gpui::{point, px, Modifiers, MouseButton};

const FILEVAULT: &str = r#"{"blockdevices":[
{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"}]},
{"name":"sdb2","path":"/dev/sdb2","type":"part","label":"Backup","mountpoints":[null],"fstype":"cs_fvault2","rm":true,"size":64000000000}
]}"#;
const PLACES: &str = r#"{"rail":"shown","sidebarWidth":192}"#;
const SAID: &str = "Flea cannot unlock FileVault, so open Backup on a Mac.";

fn said(shell: &Entity<Shell>, service: &FakeDevices, cx: &mut VisualTestContext) {
    assert_eq!(ipc(shell, "lastMessage", &[], cx).stdout.trim(), SAID);
    assert_eq!(
        ipc(shell, "statusError", &[], cx).stdout.trim(),
        "false",
        "one foreground sentence, since nothing failed"
    );
    let lane = shell.update(cx, |shell, cx| {
        let catalog = shell.locale.catalog.clone();
        shell.status_messages(cx, |messages, _| messages.line(&catalog, "").hint)
    });
    assert!(
        lane.contains("esc dismisses"),
        "esc dismisses follows it: {lane}"
    );
    assert!(
        ipc(shell, "unlockState", &[], cx)
            .stdout
            .contains("\"opened\":false"),
        "no passphrase is offered"
    );
    assert!(menu_rows(shell, cx).is_empty(), "no menu opens");
    let jobs = argv_lines(service);
    assert!(
        !jobs.iter().any(
            |job| (job.starts_with("gio mount") && job != "gio mount -li")
                || job.starts_with("udisksctl")
        ),
        "nothing tries to mount or unlock it: {jobs:?}"
    );
}

fn cursor(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<usize> {
    producer(shell, cx).read_with(cx, |producer, _| producer.cursor())
}

fn backup_at(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> gpui::Point<gpui::Pixels> {
    producer(shell, cx).read_with(cx, |producer, _| {
        let laid = producer.laid.borrow();
        let row = laid
            .rows
            .iter()
            .find(|row| row.label == "Backup")
            .expect("the rail paints the FileVault row");
        point(
            px(row.label_rect.x + 4.),
            px(row.rect.y + row.rect.height / 2.),
        )
    })
}

#[gpui::test]
fn filevault_row_draws_locked_with_the_lock_mark(cx: &mut TestAppContext) {
    let (shell, _service, mut cx) = root_with(cx, PLACES, FILEVAULT);
    let entries = ipc(&shell, "railEntries", &[], &mut cx).stdout;
    let entries = jsondoc::parse(entries.trim()).unwrap();
    let backup = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row.get("label").and_then(|l| l.as_str()) == Some("Backup"))
        .expect("railEntries lists the FileVault row")
        .clone();
    assert_eq!(backup.get("locked").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(backup.get("glyph").and_then(|v| v.as_str()), Some("lock"));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn filevault_click_says_flea_cannot_unlock_it(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = root_with(cx, PLACES, FILEVAULT);
    let at = backup_at(&shell, &mut cx);
    let before = cursor(&shell, &mut cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    native_frames(&mut cx);
    said(&shell, &service, &mut cx);
    assert_eq!(
        cursor(&shell, &mut cx),
        before,
        "a click leaves the cursor where it was"
    );
    cx.simulate_keystrokes("escape");
    native_frames(&mut cx);
    assert_eq!(
        ipc(&shell, "lastMessage", &[], &mut cx).stdout.trim(),
        "",
        "esc dismisses it"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn filevault_return_says_it_and_keeps_the_rail_cursor(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = root_with(cx, PLACES, FILEVAULT);
    let row = walk_to(&shell, "Backup", &mut cx);
    cx.simulate_keystrokes("enter");
    native_frames(&mut cx);
    said(&shell, &service, &mut cx);
    assert_eq!(
        producer(&shell, &mut cx).read_with(&cx, |p, _| p.cursor()),
        Some(row.index),
        "enter keeps the cursor on the row"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn filevault_right_click_opens_no_menu_and_does_what_a_click_does(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = root_with(cx, PLACES, FILEVAULT);
    let at = backup_at(&shell, &mut cx);
    let before = cursor(&shell, &mut cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    native_frames(&mut cx);
    assert!(!shell.read_with(&cx, |shell, _| shell.menu_opened()));
    said(&shell, &service, &mut cx);
    assert_eq!(
        cursor(&shell, &mut cx),
        before,
        "a right click leaves the cursor where it was"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn filevault_menu_key_opens_no_menu_and_says_it(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = root_with(cx, PLACES, FILEVAULT);
    walk_to(&shell, "Backup", &mut cx);
    cx.simulate_keystrokes("m");
    native_frames(&mut cx);
    assert!(!shell.read_with(&cx, |shell, _| shell.menu_opened()));
    said(&shell, &service, &mut cx);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// B166: the FileVault row beside a LUKS row, so the sentence can stand when the passphrase card opens.
const FILEVAULT_LUKS: &str = r#"{"blockdevices":[
{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"}]},
{"name":"sdb2","path":"/dev/sdb2","type":"part","label":"Backup","mountpoints":[null],"fstype":"cs_fvault2","rm":true,"size":64000000000},
{"name":"sdb3","path":"/dev/sdb3","type":"part","label":"Archive","mountpoints":[null],"fstype":"crypto_LUKS","fsver":"2","rm":true,"size":64000000000}
]}"#;

fn strip(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, String, String) {
    (
        ipc(shell, "lastMessage", &[], cx).stdout.trim().to_owned(),
        ipc(shell, "statusError", &[], cx).stdout.trim().to_owned(),
        ipc(shell, "statusSecondary", &[], cx)
            .stdout
            .trim()
            .to_owned(),
    )
}

fn card_opened(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    ipc(shell, "unlockState", &[], cx)
        .stdout
        .contains("\"opened\":true")
}

fn open_archive_card(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    walk_to(shell, "Archive", cx);
    cx.simulate_keystrokes("enter");
    native_frames(cx);
    assert!(
        card_opened(shell, cx),
        "enter on the LUKS row opens the card"
    );
}

const BLANK: (&str, &str, &str) = ("", "false", "");

#[gpui::test]
fn the_unlock_card_takes_the_filevault_sentence_and_its_esc_hint_for_good(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = root_with(cx, PLACES, FILEVAULT_LUKS);
    let at = backup_at(&shell, &mut cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    native_frames(&mut cx);
    said(&shell, &service, &mut cx);
    open_archive_card(&shell, &mut cx);
    let (message, error, lane) = strip(&shell, &mut cx);
    assert_eq!(
        (message.as_str(), error.as_str(), lane.as_str()),
        BLANK,
        "under the card esc closes the card, so no sentence offers esc dismisses"
    );
    cx.simulate_keystrokes("escape");
    native_frames(&mut cx);
    assert!(!card_opened(&shell, &mut cx), "esc closes the card");
    let (message, error, lane) = strip(&shell, &mut cx);
    assert_eq!(
        (message.as_str(), error.as_str(), lane.as_str()),
        BLANK,
        "the sentence does not come back when the card closes"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn the_unlock_card_takes_a_standing_mount_error_for_good(cx: &mut TestAppContext) {
    let (shell, _service, mut cx) = root_with(cx, PLACES, FILEVAULT_LUKS);
    shell.update(&mut cx, |shell, cx| {
        shell.status_messages(cx, |messages, now| {
            messages.say(
                "Backup could not be mounted.",
                true,
                "",
                flea::ui_logic_status_feedback::status::Hint::None,
                now,
            )
        })
    });
    native_frames(&mut cx);
    assert!(strip(&shell, &mut cx).2.contains("esc dismisses"));
    open_archive_card(&shell, &mut cx);
    let (message, error, lane) = strip(&shell, &mut cx);
    assert_eq!((message.as_str(), error.as_str(), lane.as_str()), BLANK);
    cx.simulate_keystrokes("escape");
    native_frames(&mut cx);
    assert!(!card_opened(&shell, &mut cx));
    let (message, error, lane) = strip(&shell, &mut cx);
    assert_eq!((message.as_str(), error.as_str(), lane.as_str()), BLANK);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn the_key_sheet_takes_a_standing_error_for_good(cx: &mut TestAppContext) {
    let (shell, _service, mut cx) = root_with(cx, PLACES, FILEVAULT_LUKS);
    shell.update(&mut cx, |shell, cx| {
        shell.status_messages(cx, |messages, now| {
            messages.say(
                "Backup could not be mounted.",
                true,
                "",
                flea::ui_logic_status_feedback::status::Hint::None,
                now,
            )
        })
    });
    native_frames(&mut cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.open_sheet(window, cx)));
    native_frames(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.settings.sheet.is_some()));
    let (message, error, lane) = strip(&shell, &mut cx);
    assert_eq!((message.as_str(), error.as_str(), lane.as_str()), BLANK);
    cx.simulate_keystrokes("escape");
    native_frames(&mut cx);
    assert!(
        shell.read_with(&cx, |shell, _| shell.settings.sheet.is_none()),
        "esc closes the sheet"
    );
    let (message, error, lane) = strip(&shell, &mut cx);
    assert_eq!((message.as_str(), error.as_str(), lane.as_str()), BLANK);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
