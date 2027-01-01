//! Stale open-menu Hide guard and concurrent two-window 65th Hide limit notice regressions.
use super::*;

const SHARED_LVM_TWO: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","fstype":"btrfs","mountpoints":["/"]}]},"#,
    r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
    r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
    r#"]}"#,
);

const SHARED_LVM_ONLY_OTHER: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","fstype":"btrfs","mountpoints":["/"]}]},"#,
    r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
    r#"]}"#,
);

const SHARED_LVM_UUID_REPLACED: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","fstype":"btrfs","mountpoints":["/"]}]},"#,
    r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"replaced-lvm-uuid"},"#,
    r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
    r#"]}"#,
);

fn hidden_ids(shell: &Entity<Shell>, cx: &VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        flea::ui_logic_device_rail::hidden::hidden_devices(&shell.launch.settings.data)
            .into_iter()
            .map(|d| d.id)
            .collect()
    })
}

#[gpui::test]
fn open_device_menu_rejects_unplugged_sibling_and_uuid_replaced_target_on_hide(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    // Case 1: vg-data unplugged while its menu is open -> must NOT hide surviving vg-other or write a record.
    let (shell, service, mut vcx) = root_with(
        cx,
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true}"#,
        SHARED_LVM_TWO,
    );
    walk_to(&shell, "Data", &mut vcx);
    vcx.simulate_keystrokes("m");
    native_frames(&mut vcx);
    let rows = menu_rows(&shell, &mut vcx);
    let hide_at = rows.iter().position(|id| id == "hideDevice").unwrap();

    shell.update(&mut vcx, |shell, cx| {
        let join = shell.rail.as_ref().expect("rail");
        join.devices.update(cx, |source, cx| source.poll_now(cx));
    });
    native_frames(&mut vcx);
    service.answer("lsblk", 1, SHARED_LVM_ONLY_OTHER);
    native_frames(&mut vcx);

    vcx.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_at)));
    native_frames(&mut vcx);
    assert!(
        hidden_ids(&shell, &vcx).is_empty(),
        "unplugged menu target must never persist a stale hidden record"
    );
    assert_eq!(
        drawn_device_labels(&shell, &mut vcx),
        vec!["minipc", "Other"],
        "surviving sibling vg-other must stay visible"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());

    // Case 2: vg-data UUID replaced in place while its menu is open -> must NOT hide or write a stale record.
    let (shell, service, mut cx) = root_with(
        cx,
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true}"#,
        SHARED_LVM_TWO,
    );
    walk_to(&shell, "Data", &mut cx);
    cx.simulate_keystrokes("m");
    native_frames(&mut cx);
    let rows = menu_rows(&shell, &mut cx);
    let hide_at = rows.iter().position(|id| id == "hideDevice").unwrap();

    shell.update(&mut cx, |shell, cx| {
        let join = shell.rail.as_ref().expect("rail");
        join.devices.update(cx, |source, cx| source.poll_now(cx));
    });
    native_frames(&mut cx);
    service.answer("lsblk", 1, SHARED_LVM_UUID_REPLACED);
    native_frames(&mut cx);

    cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_at)));
    native_frames(&mut cx);
    assert!(
        hidden_ids(&shell, &cx).is_empty(),
        "UUID-replaced menu target must never persist a stale record"
    );
    assert_eq!(
        drawn_device_labels(&shell, &mut cx),
        vec!["minipc", "Data", "Other"],
        "UUID-replaced drive stays visible"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn concurrent_two_window_65th_hide_reports_limit_once_and_converges_without_retry(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "flea-concurrent-hide-limit-{}-{stamp}",
        std::process::id()
    ));
    let state_dir = root.join("state");
    let config_dir = root.join("config");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    let store = flea::uistore::Store::at(&state_dir, &config_dir);

    let seed_json: Vec<String> = (0..63)
        .map(|i| format!(r#"{{"id":"partuuid:seed-{i:02}","label":"Seed {i}"}}"#))
        .collect();
    let places = format!(
        r#"{{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{}]}}"#,
        seed_json.join(",")
    );
    let seed_patch = flea::jsondoc::parse(&format!(r#"{{"places":{places}}}"#)).unwrap();
    store.update_preferences(&seed_patch).unwrap();

    let (win_a, _svc_a, mut cx_a) = root_with(cx, &places, MULTI_DRIVE);
    let (win_b, _svc_b, mut cx_b) = root_with(cx, &places, MULTI_DRIVE);
    let rx_a = win_a.update(&mut cx_a, |shell, _| shell.install_test_settings_worker());
    let rx_b = win_b.update(&mut cx_b, |shell, _| shell.install_test_settings_worker());

    // Window A hides WorkSSD while Window B (still at 63) hides MediaDrive concurrently.
    walk_to(&win_a, "WorkSSD", &mut cx_a);
    cx_a.simulate_keystrokes("m");
    native_frames(&mut cx_a);
    let hide_a = menu_rows(&win_a, &mut cx_a)
        .iter()
        .position(|id| id == "hideDevice")
        .unwrap();
    cx_a.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_a)));
    native_frames(&mut cx_a);

    walk_to(&win_b, "MediaDrive", &mut cx_b);
    cx_b.simulate_keystrokes("m");
    native_frames(&mut cx_b);
    let hide_b = menu_rows(&win_b, &mut cx_b)
        .iter()
        .position(|id| id == "hideDevice")
        .unwrap();
    cx_b.simulate_keystrokes(&format!("{}enter", "down ".repeat(hide_b)));
    native_frames(&mut cx_b);

    let (rev_a, patch_a, _) = rx_a.try_recv().expect("window A queued hide write");
    let (rev_b, patch_b, _) = rx_b.try_recv().expect("window B queued hide write");

    // Window A wins the locked write first; Window B's 65th add is refused under the lock.
    cx_a.update(|window, cx| {
        win_a.update(cx, |shell, cx| {
            shell.apply_test_store_write(&store, rev_a, patch_a, window, cx);
        });
    });
    cx_b.update(|window, cx| {
        win_b.update(cx, |shell, cx| {
            shell.apply_test_store_write(&store, rev_b, patch_b, window, cx);
        });
    });
    native_frames(&mut cx_a);
    native_frames(&mut cx_b);

    let ids_a = hidden_ids(&win_a, &cx_a);
    let ids_b = hidden_ids(&win_b, &cx_b);
    assert_eq!(ids_a.len(), 64);
    assert_eq!(
        ids_a, ids_b,
        "both windows converge to identical 64 records"
    );
    assert_eq!(ids_a[0], "partuuid:seed-00");
    assert_eq!(ids_a[62], "partuuid:seed-62");
    assert_eq!(ids_a[63], "partuuid:aaaa1111-2222-3333-4444-555566667777");

    let notice_a = win_a.update(&mut cx_a, |shell, cx| {
        let catalog = Arc::clone(&shell.locale.catalog);
        shell.status_messages(cx, |messages, _| messages.line(&catalog, "").primary)
    });
    let notice_b = win_b.update(&mut cx_b, |shell, cx| {
        let catalog = Arc::clone(&shell.locale.catalog);
        shell.status_messages(cx, |messages, _| messages.line(&catalog, "").primary)
    });
    assert!(notice_a.is_empty(), "winning window shows no limit notice");
    assert_eq!(
        notice_b,
        "You can hide up to 64 drives. Restore one in Settings > Places first."
    );
    assert_eq!(
        drawn_device_labels(&win_b, &mut cx_b),
        vec!["minipc", "MediaDrive"],
        "losing window converges to authoritative state without hiding MediaDrive"
    );
    win_b.read_with(&cx_b, |shell, _| {
        assert!(
            shell.settings.failed.is_empty(),
            "no retry loop on cap refusal"
        );
        assert!(
            shell.settings.pending.is_empty(),
            "pending queue drained cleanly"
        );
    });

    win_a.update(&mut cx_a, |shell, _| shell.stop_for_app_quit());
    win_b.update(&mut cx_b, |shell, _| shell.stop_for_app_quit());
    let _ = std::fs::remove_dir_all(&root);
}
