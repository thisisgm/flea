//! Folded sections through the real shell: keys in every preset, the palette, tab icons and a late unlock.
use super::{plugins::publish_tailnet, *};
use crate::tabs::state::{pack, Tab};
use flea::ui_logic_device_rail::{
    Group as SourceGroup, Kind as SourceKind, RailEntry as SourceRow,
};

const NO_DRIVES: &str = r#"{"blockdevices":[]}"#;

fn heading(producer: &Entity<Producer>, title: &str, cx: &mut VisualTestContext) -> usize {
    producer.read_with(cx, |producer, _| {
        let drawn = &producer.provider.drawn;
        drawn.iter().position(|s| s.heading == title).unwrap()
    })
}

fn held(producer: &Entity<Producer>, cx: &mut VisualTestContext) -> (Option<usize>, Option<usize>) {
    producer.read_with(cx, |producer, _| {
        let model = producer.model.borrow();
        (model.heading_cursor, model.cursor)
    })
}

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    frame(cx);
}

fn preset(name: &str) -> String {
    SETTINGS.replacen('{', &format!(r#"{{"keys":"{name}","#), 1)
}

fn headings_take_the_cursor_keys(name: &str, cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(&preset(name), cx);
    ready(&service, &mut cx);
    let producer = producer(&shell, &mut cx);
    let (favorites, devices) = (
        heading(&producer, "FAVORITES", &mut cx),
        heading(&producer, "DEVICES", &mut cx),
    );
    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    let last = labels(&shell, &mut cx).len() - 1;
    for (up, down) in [("up", "down"), ("k", "j")] {
        producer.update(&mut cx, |producer, cx| producer.set_cursor(last, cx));
        press("left", &mut cx);
        assert_eq!(
            held(&producer, &mut cx),
            (Some(devices), None),
            "{name}: left"
        );
        press(up, &mut cx);
        assert_eq!(
            held(&producer, &mut cx),
            (Some(favorites), None),
            "{name}: {up}"
        );
        press(down, &mut cx);
        assert_eq!(
            held(&producer, &mut cx),
            (Some(devices), None),
            "{name}: {down}"
        );
    }
}

#[gpui::test]
fn default_keys_walk_the_headings(cx: &mut TestAppContext) {
    headings_take_the_cursor_keys("default", cx);
}

#[gpui::test]
fn vim_keys_walk_the_headings(cx: &mut TestAppContext) {
    headings_take_the_cursor_keys("vim", cx);
}

#[gpui::test]
fn commander_keys_walk_the_headings(cx: &mut TestAppContext) {
    headings_take_the_cursor_keys("commander", cx);
}

fn keys_outlive_the_last_drive(name: &str, cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(&preset(name), cx);
    ready(&service, &mut cx);
    let producer = producer(&shell, &mut cx);
    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    producer.update(&mut cx, |producer, cx| {
        for index in 0..producer.sections.len() {
            producer.toggle_heading(index, cx);
        }
        assert_eq!(producer.count(), 0);
    });
    for _ in 0..4 {
        press("down", &mut cx);
    }
    let devices = heading(&producer, "DEVICES", &mut cx);
    assert_eq!(held(&producer, &mut cx), (Some(devices), None), "{name}");
    source(&shell, &mut cx).update(&mut cx, |source, cx| {
        source.on_watch_wake(crate::g2::device_rail::watch::WakeKind::ALL, cx);
    });
    cx.run_until_parked();
    service.answer("lsblk", 1, NO_DRIVES);
    service.answer("gio", 1, "");
    frame(&mut cx);
    for key in ["down", "up", "left", "j", "k"] {
        press(key, &mut cx);
        let (heading, row) = held(&producer, &mut cx);
        let at = heading.unwrap_or_else(|| panic!("{name}: {key} reaches a heading"));
        assert!(row.is_none(), "{name}: {key}");
        assert!(
            producer.read_with(&cx, |p, _| p.expandable(at)),
            "{name}: {key}"
        );
        // Every key has to recover on its own.
        producer.update(&mut cx, |producer, _| {
            producer.model.borrow_mut().heading_cursor = None;
            producer.model.borrow_mut().cursor = Some(3);
        });
    }
}

#[gpui::test]
fn default_keys_outlive_the_last_drive(cx: &mut TestAppContext) {
    keys_outlive_the_last_drive("default", cx);
}

#[gpui::test]
fn vim_keys_outlive_the_last_drive(cx: &mut TestAppContext) {
    keys_outlive_the_last_drive("vim", cx);
}

#[gpui::test]
fn commander_keys_outlive_the_last_drive(cx: &mut TestAppContext) {
    keys_outlive_the_last_drive("commander", cx);
}

fn shares() -> Vec<SourceRow> {
    ["MediaNAS", "ArchiveNAS"]
        .map(|label| SourceRow {
            label: label.into(),
            path: format!("/mnt/{label}"),
            uri: format!("/mnt/{label}"),
            group: SourceGroup::Network,
            kind: SourceKind::Share,
            glyph: "server".into(),
            fstype: "fuse.rclone".into(),
            mounted: true,
            ..SourceRow::default()
        })
        .into()
}

/// The fixture rail with two shares, NETWORK folded and the drives drawn below it.
fn folded_network(
    state: &str,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, Entity<Producer>, VisualTestContext) {
    let (shell, service, mut cx) = open(state, cx);
    ready(&service, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.ensure_network(window, cx);
            shell.network_publish(Some(shares()), cx);
            window.focus(&shell.focus, cx);
        })
    });
    frame(&mut cx);
    let producer = producer(&shell, &mut cx);
    let network = heading(&producer, "NETWORK", &mut cx);
    producer.update(&mut cx, |producer, cx| {
        let share = |p: &Producer| {
            let mut rows = p.entries().into_iter();
            rows.position(|row| row.label == "ArchiveNAS")
        };
        let at = share(producer).expect("the share is drawn first");
        producer.toggle_heading(network, cx);
        assert_eq!(share(producer), None);
        let instead = producer
            .entry_at(at)
            .expect("another row sits at its index");
        assert_ne!(instead.path, "/mnt/ArchiveNAS");
    });
    frame(&mut cx);
    (shell, producer, cx)
}

#[gpui::test]
fn the_palette_opens_a_share_folded_away(cx: &mut TestAppContext) {
    let (shell, producer, mut cx) = folded_network("{}", cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.simulate_input("ArchiveNAS");
    cx.run_until_parked();
    let before = held(&producer, &mut cx);
    let found = shell.read_with(&cx, |shell, cx| {
        let sheet = shell.settings.sheet.as_ref().expect("the palette opened");
        let ranked = &sheet.read(cx).sheet.ranked;
        ranked.first().map(|row| row.name.clone())
    });
    assert_eq!(found.as_deref(), Some("ArchiveNAS"));
    press("enter", &mut cx);
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.place(), "/mnt/ArchiveNAS");
    });
    assert_eq!(
        held(&producer, &mut cx),
        before,
        "no drawn row stands for it"
    );
}

#[gpui::test]
fn an_icon_tab_keeps_the_mark_of_a_share_folded_away(cx: &mut TestAppContext) {
    let (shell, _, mut cx) = folded_network(r#"{"tabsAsIcons":true}"#, cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        let tabs = ["/files", "/mnt/ArchiveNAS"].map(Tab::at).into();
        shell.strip.tabs[0].tabs = Some(pack(tabs, 0, None));
        shell.sync_tabs(window, cx);
        let frame = &shell.strip.snapshot.as_ref().unwrap().frame;
        let icons = frame.icons.as_ref().expect("the strip draws marks");
        assert_eq!(icons.paths[1], "/mnt/ArchiveNAS");
        assert_eq!(icons.marks[1], "server");
    });
}

fn unlock_lands_beside_a_held_heading(plugin: bool, folded: bool, cx: &mut TestAppContext) {
    let locked = BLOCKS.replace(
        r#""label":"Backup","mountpoints":[null],"fstype":"ext4""#,
        r#""label":"Backup","mountpoints":[null],"fstype":"crypto_LUKS","fsver":"2""#,
    );
    assert_ne!(locked, BLOCKS);
    let (shell, service, mut cx) = open(SETTINGS, cx);
    service.answer("lsblk", 0, &locked);
    service.answer("gio", 0, "");
    frame(&mut cx);
    if plugin {
        publish_tailnet(&shell, &mut cx);
        assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));
    }
    let producer = producer(&shell, &mut cx);
    let row = labels(&shell, &mut cx)
        .iter()
        .position(|label| label == "Backup")
        .unwrap();
    producer.update(&mut cx, |producer, cx| producer.set_cursor(row, cx));
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.open_unlock(
            0,
            "/dev/sdb1",
            "Backup",
            2_000_000,
            "crypto_LUKS",
            window,
            cx,
        )
    });
    frame(&mut cx);
    press("s e c r e t enter", &mut cx);
    let devices = heading(&producer, "DEVICES", &mut cx);
    producer.update(&mut cx, |producer, cx| {
        assert!(producer.heading_key("left", cx));
        assert!(producer.heading_key("enter", cx));
        if !folded {
            assert!(producer.heading_key("enter", cx));
        }
        assert_eq!(producer.sections[devices].rows.is_empty(), folded);
    });
    assert_eq!(held(&producer, &mut cx), (Some(devices), None));
    service.answer("udisksctl", 0, "Unlocked /dev/sdb1 as /dev/dm-0.\n");
    frame(&mut cx);
    service.answer(
        "udisksctl",
        1,
        "Mounted /dev/dm-0 at /run/media/gm/Backup.\n",
    );
    frame(&mut cx);
    let mounted = locked.replace(
        r#""label":"Backup","mountpoints":[null],"#,
        r#""label":"Backup","mountpoints":[null],"children":[{"name":"dm-0","path":"/dev/dm-0","type":"crypt","label":"Backup","mountpoints":["/run/media/gm/Backup"],"fstype":"ext4","size":2000000}],"#,
    );
    service.answer("lsblk", 1, &mounted);
    frame(&mut cx);
    let listed = source(&shell, &mut cx).read_with(&cx, |source, _| {
        let mut drives = source.drawn_devices();
        drives.any(|drive| drive.path == "/run/media/gm/Backup")
    });
    assert!(listed, "the unlocked drive is listed");
    assert_eq!(
        held(&producer, &mut cx),
        (Some(devices), None),
        "the DEVICES heading keeps the cursor"
    );
}

#[gpui::test]
fn a_late_unlock_leaves_folded_drives_alone(cx: &mut TestAppContext) {
    unlock_lands_beside_a_held_heading(false, true, cx);
}

#[gpui::test]
fn a_late_unlock_never_lands_on_the_plugin_below(cx: &mut TestAppContext) {
    unlock_lands_beside_a_held_heading(true, true, cx);
}

#[gpui::test]
fn a_late_unlock_leaves_the_heading_over_open_drives(cx: &mut TestAppContext) {
    unlock_lands_beside_a_held_heading(false, false, cx);
}
