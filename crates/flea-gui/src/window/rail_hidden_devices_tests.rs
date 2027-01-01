//! End-to-end GPUI rail Hide action, cursor recovery, 65th-drive refusal, and Settings > Places Enter/Space restore.
use super::*;
use flea::ui_logic_settings_pages::rows::Kind as SettingsKind;

#[path = "rail_hidden_devices_narrow_tests.rs"]
mod narrow_tests;
#[path = "rail_hidden_devices_r10_tests.rs"]
mod r10_tests;
#[path = "rail_hidden_devices_r3_tests.rs"]
mod r3_tests;
#[path = "rail_hidden_devices_r5_hu_tests.rs"]
mod r5_hu_tests;
#[path = "rail_hidden_devices_r5_tests.rs"]
mod r5_tests;
#[path = "rail_hidden_devices_r6_reveal_tests.rs"]
mod r6_reveal_tests;
#[path = "rail_hidden_devices_r6_tests.rs"]
mod r6_tests;
#[path = "rail_hidden_devices_r7_hu_tests.rs"]
mod r7_hu_tests;
#[path = "rail_hidden_devices_r7_tests.rs"]
mod r7_tests;
#[path = "rail_hidden_devices_r8_hu_tests.rs"]
mod r8_hu_tests;
#[path = "rail_hidden_devices_r8_tests.rs"]
mod r8_tests;
#[path = "rail_hidden_devices_r9_hu_tests.rs"]
mod r9_hu_tests;
#[path = "rail_hidden_devices_search_tests.rs"]
mod search_tests;
#[path = "rail_hidden_devices_ui_tests.rs"]
mod ui_tests;

const MULTI_DRIVE: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","model":"APPLE SSD AP2048Z","children":["#,
    r#"{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","fstype":"apfs","parttype":"69646961-6700-11aa-aa11-00306543ecac","mountpoints":[null]},"#,
    r#"{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","fstype":"apfs","parttype":"7c3457ef-0000-11aa-aa11-00306543ecac","mountpoints":[null]},"#,
    r#"{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","fstype":"btrfs","mountpoints":["/"]},"#,
    r#"{"name":"nvme0n1p7","path":"/dev/nvme0n1p7","type":"part","fstype":"apfs","parttype":"52637672-7900-11aa-aa11-00306543ecac","mountpoints":[null]}"#,
    r#"]},"#,
    r#"{"name":"sda","path":"/dev/sda","type":"disk","rm":true,"tran":"usb","children":["#,
    r#"{"name":"sda1","path":"/dev/sda1","type":"part","label":"WorkSSD","mountpoints":["/run/media/gm/WorkSSD"],"fstype":"ext4","rm":true,"partuuid":"aaaa1111-2222-3333-4444-555566667777","size":128000000000},"#,
    r#"{"name":"sda2","path":"/dev/sda2","type":"part","label":"MediaDrive","mountpoints":["/run/media/gm/MediaDrive"],"fstype":"exfat","rm":true,"partuuid":"bbbb1111-2222-3333-4444-555566667777","size":256000000000}"#,
    r#"]}]}"#,
);

fn drawn_device_labels(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, cx| {
        let join = shell.rail.as_ref().expect("rail");
        join.places
            .read(cx)
            .entries()
            .into_iter()
            .filter(|entry| entry.group == flea::ui_logic_rail_places::rail::Group::Device)
            .map(|entry| entry.label)
            .collect()
    })
}

fn focused_rail_label(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |shell, cx| {
        let join = shell.rail.as_ref().expect("rail");
        let places = join.places.read(cx);
        let cursor = places.cursor()?;
        places
            .entries()
            .get(cursor)
            .map(|entry| entry.label.clone())
    })
}

fn open_places_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(window, cx);
            if let Some(panel) = shell.settings.panel.clone() {
                panel.update(cx, |view, cx| {
                    view.panel.choose("places");
                    window.focus(&view.focus, cx);
                    cx.notify();
                });
            }
        });
    });
    native_frames(cx);
}

fn step_to_hidden_row(shell: &Entity<Shell>, target_id: &str, cx: &mut VisualTestContext) {
    // Enter the Places pane via Tab from the Settings rail, then walk with Down keys.
    let on_rail = shell.read_with(cx, |shell, cx| {
        shell.settings.panel.as_ref().unwrap().read(cx).panel.side
            == crate::g2::settings_pages::panel::Side::Rail
    });
    if on_rail {
        cx.simulate_keystrokes("tab");
        native_frames(cx);
    }
    for _ in 0..40 {
        let current = shell.read_with(cx, |shell, cx| {
            let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
            panel.rows[panel.cursor].id.clone()
        });
        if current == target_id {
            return;
        }
        cx.simulate_keystrokes("down");
        native_frames(cx);
    }
    panic!("keyboard Down navigation did not reach {target_id}");
}

#[gpui::test]
fn rail_hide_recovers_rail_cursor_and_settings_places_restores_on_enter_and_space(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (shell, service, mut cx) = root_with(
        cx,
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true}"#,
        MULTI_DRIVE,
    );
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "WorkSSD", "MediaDrive"],
        "Apple Silicon unmounted APFS/ISC/Recovery partitions are auto-hidden on launch"
    );

    // Keyboard Hide on WorkSSD immediately focuses next visible sibling (MediaDrive).
    walk_to(&shell, "WorkSSD", &mut cx);
    let polls_before = argv_lines(&service)
        .iter()
        .filter(|line| line.starts_with("lsblk"))
        .count();
    cx.simulate_keystrokes("m");
    native_frames(&mut cx);
    let rows = menu_rows(&shell, &mut cx);
    assert_eq!(
        rows,
        ["open", "unmountVolume", "eject", "flashImage", "hideDevice"]
    );
    let hide_at = rows.iter().position(|id| id == "hideDevice").unwrap();
    cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_at)));
    native_frames(&mut cx);

    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "MediaDrive"],
        "WorkSSD disappears immediately while host disk and sibling partition stay"
    );
    assert_eq!(
        focused_rail_label(&shell, &mut cx).as_deref(),
        Some("MediaDrive"),
        "keyboard Hide recovers rail cursor onto next visible sibling immediately"
    );
    let polls_after = argv_lines(&service)
        .iter()
        .filter(|line| line.starts_with("lsblk"))
        .count();
    assert_eq!(
        polls_before, polls_after,
        "hiding filters in memory without an extra lsblk poll"
    );

    // Because rail cursor recovered onto MediaDrive, Menu works immediately to hide MediaDrive too.
    cx.simulate_keystrokes("m");
    native_frames(&mut cx);
    let rows = menu_rows(&shell, &mut cx);
    let hide_at = rows.iter().position(|id| id == "hideDevice").unwrap();
    cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_at)));
    native_frames(&mut cx);
    assert_eq!(drawn_device_labels(&shell, &mut cx), vec!["minipc"]);
    assert_eq!(
        focused_rail_label(&shell, &mut cx).as_deref(),
        Some("minipc"),
        "hiding last volume falls back to previous visible DEVICES row"
    );

    let stored = shell.read_with(&cx, |shell, _| {
        flea::ui_logic_device_rail::hidden::hidden_devices(&shell.launch.settings.data)
    });
    assert_eq!(stored.len(), 2);

    // Open Settings > Places, navigate with real Down keys to WorkSSD, restore with Enter.
    open_places_settings(&shell, &mut cx);
    step_to_hidden_row(
        &shell,
        "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777",
        &mut cx,
    );
    cx.simulate_keystrokes("enter");
    native_frames(&mut cx);
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "WorkSSD"],
        "Enter restores WorkSSD immediately"
    );

    // Cursor stays on the remaining HiddenDevice (MediaDrive); Space restores it and clears the group.
    let current_id = shell.read_with(&cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        panel.rows[panel.cursor].id.clone()
    });
    assert_eq!(
        current_id,
        "hiddenDevice:partuuid:bbbb1111-2222-3333-4444-555566667777"
    );
    cx.simulate_keystrokes("space");
    native_frames(&mut cx);

    shell.read_with(&cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert!(
            !panel
                .rows
                .iter()
                .any(|row| row.kind == SettingsKind::HiddenDevice),
            "HiddenDevice rows clear once the last hidden drive is shown"
        );
        assert!(
            !panel.rows.iter().any(|row| {
                row.label
                    == flea::ui_logic_settings_pages::Text::Key("settings.group.hidden_devices")
            }),
            "Hidden Drives heading vanishes once empty"
        );
        assert!(
            flea::ui_logic_settings_pages::rows::focusable(&panel.rows[panel.cursor]),
            "focus lands on a valid focusable row after the hidden section disappears"
        );
    });
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "WorkSSD", "MediaDrive"],
        "both drives reappear in the DEVICES rail immediately"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn rail_hide_refuses_65th_drive_with_localized_notice_without_displacing_saved_records(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let saved: Vec<String> = (0..64)
        .map(|i| format!(r#"{{"id":"partuuid:saved-{i:02}","label":"Saved {i}"}}"#))
        .collect();
    let places = format!(
        r#"{{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{}]}}"#,
        saved.join(",")
    );
    let (shell, _service, mut cx) = root_with(cx, &places, MULTI_DRIVE);

    walk_to(&shell, "WorkSSD", &mut cx);
    cx.simulate_keystrokes("m");
    native_frames(&mut cx);
    let rows = menu_rows(&shell, &mut cx);
    let hide_at = rows.iter().position(|id| id == "hideDevice").unwrap();
    cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_at)));
    native_frames(&mut cx);

    let notice = shell.update(&mut cx, |shell, cx| {
        let catalog = Arc::clone(&shell.locale.catalog);
        shell.status_messages(cx, |messages, _| messages.line(&catalog, "").primary)
    });
    assert_eq!(
        notice,
        "You can hide up to 64 drives. Restore one in Settings > Places first."
    );
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "WorkSSD", "MediaDrive"],
        "refused 65th drive stays visible"
    );
    let stored = shell.read_with(&cx, |shell, _| {
        flea::ui_logic_device_rail::hidden::hidden_devices(&shell.launch.settings.data)
    });
    assert_eq!(stored.len(), 64);
    assert_eq!(stored[0].id, "partuuid:saved-00");
    assert_eq!(stored[63].id, "partuuid:saved-63");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn unrelated_external_unplug_does_not_remap_rail_cursor_onto_sibling(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (shell, service, mut cx) = root_with(
        cx,
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true}"#,
        MULTI_DRIVE,
    );
    walk_to(&shell, "WorkSSD", &mut cx);

    // External unplug removes WorkSSD without an intentional Hide action.
    const WITHOUT_WORKSSD: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","fstype":"btrfs","mountpoints":["/"]}]},"#,
        r#"{"name":"sda2","path":"/dev/sda2","type":"part","label":"MediaDrive","mountpoints":["/run/media/gm/MediaDrive"],"fstype":"exfat","rm":true,"partuuid":"bbbb1111-2222-3333-4444-555566667777"}"#,
        r#"]}"#,
    );
    shell.update(&mut cx, |shell, cx| {
        let join = shell.rail.as_ref().expect("rail");
        join.devices.update(cx, |source, cx| source.poll_now(cx));
    });
    native_frames(&mut cx);
    service.answer("lsblk", 1, WITHOUT_WORKSSD);
    native_frames(&mut cx);

    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "MediaDrive"]
    );
    assert_eq!(
        focused_rail_label(&shell, &mut cx),
        None,
        "external unplug must not remap cursor onto another drive"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn settings_places_space_restores_from_normal_keyboard_navigation(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"WorkSSD"}]}"#;
    let (shell, _service, mut cx) = root_with(cx, places, MULTI_DRIVE);
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "MediaDrive"],
        "WorkSSD starts hidden"
    );

    // Open Settings > Places and walk fresh via Tab + Down directly to WorkSSD, then restore with Space alone.
    open_places_settings(&shell, &mut cx);
    step_to_hidden_row(
        &shell,
        "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777",
        &mut cx,
    );
    cx.simulate_keystrokes("space");
    native_frames(&mut cx);

    shell.read_with(&cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert!(
            !panel
                .rows
                .iter()
                .any(|row| row.kind == SettingsKind::HiddenDevice),
            "Space alone from normal navigation restores the hidden drive and clears the group"
        );
        assert!(
            !panel.rows.iter().any(|row| {
                row.label
                    == flea::ui_logic_settings_pages::Text::Key("settings.group.hidden_devices")
            }),
            "Hidden Drives heading vanishes once empty"
        );
    });
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "WorkSSD", "MediaDrive"],
        "WorkSSD reappears in DEVICES rail immediately"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
