//! Network form words and remembered share labels through the mounted window.
use super::*;
use crate::window::u07_tests::{press, read};

#[gpui::test]
fn pb_network_2_nfs_note_draws_the_board_sentences(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open(Rc::new(Recorder::default()), cx);
    cx.simulate_keystrokes("a");
    frame(&mut cx);
    let chip = read(&shell, &mut cx, "networkChipCentre", &["NFS"]);
    assert!(!chip.is_empty(), "the add key opens the network card");
    press(&mut cx, &chip, 1);
    frame(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "networkNote", &[]),
        "No password needed. The NFS server trusts this computer."
    );
}

#[gpui::test]
fn pb_network_2_tls_label_keeps_the_shipped_sentence(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open(Rc::new(Recorder::default()), cx);
    cx.simulate_keystrokes("a");
    frame(&mut cx);
    let chip = read(&shell, &mut cx, "networkChipCentre", &["FTPS"]);
    press(&mut cx, &chip, 1);
    frame(&mut cx);
    let label = shell.read_with(&cx, |shell, cx| {
        shell
            .rail
            .as_ref()
            .unwrap()
            .network
            .as_ref()
            .unwrap()
            .card
            .read(cx)
            .words
            .tls
            .clone()
    });
    assert_eq!(read(&shell, &mut cx, "networkProtocol", &[]), "FTPS");
    assert_eq!(label, "Encrypted (TLS)");
}

#[gpui::test]
fn pb_network_2_opened_share_draws_its_saved_label_as_a_root_crumb(cx: &mut TestAppContext) {
    use crate::window::dispatch::test_shell::{land, open_root};
    let recorder = Rc::new(Recorder::default());
    cx.update(|cx| {
        cx.set_global(crate::g2::device_rail::source::fixture::Services {
            runner: recorder.clone(),
            hostname: "testhost".into(),
            watch_wakes: None,
        })
    });
    let (shell, mut cx) = open_root(cx, "default");
    let first = *recorder
        .find("-li")
        .last()
        .expect("the shared mount listing");
    recorder.answer(first, 0, "Mount(0): NAS -> sftp://user@host/folder\n");
    cx.run_until_parked();
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    shell.update(&mut cx, |shell, cx| {
        shell.network_publish(Some(vec![share()]), cx)
    });
    frame(&mut cx);
    let index = shell.read_with(&cx, |shell, cx| {
        shell
            .rail
            .as_ref()
            .unwrap()
            .places
            .read(cx)
            .entries()
            .iter()
            .position(|row| row.group == Group::Network)
            .unwrap()
    });
    let centre = read(&shell, &mut cx, "railRowCentre", &[&index.to_string()]);
    press(&mut cx, &centre, 1);
    frame(&mut cx);
    let (service, origin) = shell.read_with(&cx, |shell, _| {
        let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
        (
            network.service.clone(),
            network
                .origins
                .last()
                .expect("the row opened its service")
                .token,
        )
    });
    cx.update(|_, cx| {
        service.update(cx, |_, cx| {
            cx.emit(ServiceEvent(Effect::Open {
                path: "/mounted/share".into(),
                uri: share().uri,
                label: "NAS".into(),
                origin,
            }))
        })
    });
    land(&shell, &mut cx, "/mounted/share", Vec::new(), 2);
    assert_eq!(read(&shell, &mut cx, "crumbText", &[]), "NAS");
    let scratch =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.superpowers/PB-NETWORK-2");
    std::fs::create_dir_all(&scratch).unwrap();
    let output = std::process::Command::new("mktemp")
        .args(["-d", "--"])
        .arg(scratch.join("marks.XXXXXXXX"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let sandbox = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(sandbox.is_absolute());
    std::fs::write(sandbox.join(".flea-test-sandbox"), b"").unwrap();
    let marks = sandbox.join("bookmarks");
    std::fs::write(&marks, "sftp://user@host/folder NAS\n").unwrap();
    shell.update(&mut cx, |shell, _| {
        shell.network().unwrap().bookmarks = marks.clone()
    });
    press(&mut cx, &centre, 1);
    frame(&mut cx);
    cx.simulate_keystrokes("tab");
    frame(&mut cx);
    cx.simulate_keystrokes("r");
    frame(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "railRenamingIndex", &[]),
        index.to_string()
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Work files");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    frame(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "crumbText", &[]),
        "Work files",
        "a persisted rename relabels the crumb"
    );
    assert!(std::fs::read_to_string(&marks)
        .unwrap()
        .contains("Work files"));
    assert!(sandbox.is_absolute() && sandbox.join(".flea-test-sandbox").is_file());
    std::fs::remove_dir_all(&sandbox).unwrap();
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

/// Fires Remove from Network on the row by keyboard over a sandboxed bookmarks file; answers the menu rows and the file after.
fn remove_from_network(
    cx: &mut TestAppContext,
    row: RailEntry,
    saved: &str,
    said: &str,
) -> (String, String) {
    use crate::window::dispatch::test_shell::{land, open_root};
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    shell.update(&mut cx, |shell, cx| {
        shell.network_publish(Some(vec![row]), cx)
    });
    frame(&mut cx);
    let scratch =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.superpowers/FIX-NETPLACE");
    std::fs::create_dir_all(&scratch).unwrap();
    let output = std::process::Command::new("mktemp")
        .args(["-d", "--"])
        .arg(scratch.join("marks.XXXXXXXX"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let sandbox = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(sandbox.is_absolute());
    std::fs::write(sandbox.join(".flea-test-sandbox"), b"").unwrap();
    let marks = sandbox.join("bookmarks");
    std::fs::write(&marks, saved).unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.network().unwrap().bookmarks = marks.clone();
        let producer = shell.rail.as_ref().unwrap().places.clone();
        let entries = producer.read(cx).entries();
        let index = entries
            .iter()
            .position(|row| row.group == Group::Network)
            .unwrap();
        producer.update(cx, |producer, cx| producer.set_cursor(index, cx));
        let side = shell.focus_side;
        shell.network_menu(side, &entries[index], window, cx);
    });
    frame(&mut cx);
    // 1610 (EY-280): the share's open row menu reads as visible.
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    let rows = read(&shell, &mut cx, "contextMenuEntries", &[]);
    let remove = rows
        .split('|')
        .position(|row| row == "Remove from Network")
        .expect("the share's menu offers Remove from Network")
        .to_string();
    for _ in 0..8 {
        if read(&shell, &mut cx, "contextMenuCursor", &[]) == remove {
            break;
        }
        cx.simulate_keystrokes("down");
        frame(&mut cx);
    }
    assert_eq!(read(&shell, &mut cx, "contextMenuCursor", &[]), remove);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "lastMessage", &[]), said);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    let after = std::fs::read_to_string(&marks).unwrap();
    assert!(sandbox.is_absolute() && sandbox.join(".flea-test-sandbox").is_file());
    std::fs::remove_dir_all(&sandbox).unwrap();
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    (rows, after)
}

fn mounted_share() -> RailEntry {
    RailEntry {
        mounted: true,
        path: "/mounted/share".into(),
        ..share()
    }
}

#[gpui::test]
fn ey324_remove_from_network_forgets_the_saved_line_and_says_so(cx: &mut TestAppContext) {
    let (rows, after) = remove_from_network(
        cx,
        share(),
        "sftp://user@host/folder NAS\nsmb://keep/share Keep\n",
        "NAS is forgotten",
    );
    assert_eq!(rows, "Rename|Edit Address|-|Remove from Network");
    assert_eq!(after, "smb://keep/share Keep\n");
}

#[gpui::test]
fn ey324_removing_a_mounted_share_says_it_stays_until_unmounted(cx: &mut TestAppContext) {
    let (_, after) = remove_from_network(
        cx,
        mounted_share(),
        "sftp://user@host/folder NAS\nsmb://keep/share Keep\n",
        "NAS is forgotten, and stays in the sidebar until it is unmounted",
    );
    assert_eq!(after, "smb://keep/share Keep\n");
}

#[gpui::test]
fn ey324_removing_an_unmounted_place_already_gone_says_it_is_forgotten(cx: &mut TestAppContext) {
    let (_, after) =
        remove_from_network(cx, share(), "smb://keep/share Keep\n", "NAS is forgotten");
    assert_eq!(
        after, "smb://keep/share Keep\n",
        "a file that lacks the line is left as it was"
    );
}

#[gpui::test]
fn ey324_removing_an_unsaved_mount_says_it_was_not_saved(cx: &mut TestAppContext) {
    let (_, after) = remove_from_network(
        cx,
        mounted_share(),
        "smb://keep/share Keep\n",
        "NAS is not saved, and stays in the sidebar until it is unmounted",
    );
    assert_eq!(
        after, "smb://keep/share Keep\n",
        "a file that lacks the line is left as it was"
    );
}

// German types a space with AltGr+Space, which is text, so only the plain Space chooses the menu's cursor row.
#[gpui::test]
fn altgr_space_chooses_no_network_menu_row(cx: &mut TestAppContext) {
    use crate::window::dispatch::test_shell::{german_press, land, open_root};
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    shell.update(&mut cx, |shell, cx| {
        shell.network_publish(Some(vec![share()]), cx)
    });
    frame(&mut cx);
    let index = shell.update_in(&mut cx, |shell, window, cx| {
        let producer = shell.rail.as_ref().unwrap().places.clone();
        let entries = producer.read(cx).entries();
        let index = entries
            .iter()
            .position(|row| row.group == Group::Network)
            .unwrap();
        producer.update(cx, |producer, cx| producer.set_cursor(index, cx));
        producer.read(cx).model.borrow_mut().pointer_focus = false;
        let side = shell.focus_side;
        shell.network_menu(side, &entries[index], window, cx);
        index
    });
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert_eq!(read(&shell, &mut cx, "contextMenuCursor", &[]), "0");
    cx.simulate_event(german_press("space", " ", None, true));
    frame(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "contextMenuVisible", &[]),
        "true",
        "AltGr+Space types a space and keeps the menu"
    );
    cx.simulate_event(german_press("space", " ", None, false));
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    assert_eq!(
        read(&shell, &mut cx, "railRenamingIndex", &[]),
        index.to_string(),
        "Space chooses Rename, the cursor row"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// A right press over a network menu row closes the menu without running it; one notch down steps one row down.
#[gpui::test]
fn network_menu_right_press_dismisses_and_wheel_steps_down(cx: &mut TestAppContext) {
    use crate::window::dispatch::test_shell::{land, open_root};
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    shell.update(&mut cx, |shell, cx| {
        shell.network_publish(Some(vec![share()]), cx)
    });
    frame(&mut cx);
    let open = |cx: &mut gpui::VisualTestContext| {
        shell.update_in(cx, |shell, window, cx| {
            let producer = shell.rail.as_ref().unwrap().places.clone();
            let entries = producer.read(cx).entries();
            let index = entries
                .iter()
                .position(|row| row.group == Group::Network)
                .unwrap();
            producer.update(cx, |producer, cx| producer.set_cursor(index, cx));
            producer.read(cx).model.borrow_mut().pointer_focus = false;
            let side = shell.focus_side;
            shell.network_menu(side, &entries[index], window, cx);
        });
        frame(cx);
        shell.read_with(cx, |shell, _| {
            let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
            let menu = network.menu.borrow();
            let card = menu.card.as_ref().expect("the network menu opened");
            gpui::point(
                gpui::px(card.frame.x + 20.),
                gpui::px(card.row_screen_top(0) + 8.),
            )
        })
    };
    let renaming = read(&shell, &mut cx, "railRenamingIndex", &[]);
    let rename = open(&mut cx);
    cx.simulate_mouse_move(rename, None, gpui::Modifiers::none());
    cx.simulate_mouse_down(rename, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(rename, gpui::MouseButton::Right, gpui::Modifiers::none());
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    assert_eq!(
        read(&shell, &mut cx, "railRenamingIndex", &[]),
        renaming,
        "a right press over Rename never starts a rename"
    );
    let middle = open(&mut cx);
    cx.simulate_mouse_move(middle, None, gpui::Modifiers::none());
    cx.simulate_mouse_down(middle, gpui::MouseButton::Middle, gpui::Modifiers::none());
    cx.simulate_mouse_up(middle, gpui::MouseButton::Middle, gpui::Modifiers::none());
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    assert_eq!(
        read(&shell, &mut cx, "railRenamingIndex", &[]),
        renaming,
        "a middle press over Rename never starts a rename"
    );
    let at = open(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuCursor", &[]), "0");
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(gpui::point(0., -crate::input::PLATFORM_SCROLL_GAIN)),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuCursor", &[]), "1");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
