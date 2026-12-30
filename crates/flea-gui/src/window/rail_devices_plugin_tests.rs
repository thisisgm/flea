use super::*;
use crate::g2::{device_rail::source::SETTLE_MS, plugins::tailnet_fixture::MACHINES};
use flea::ui_logic_plugin_settings::builtin::{plugins, TAILSCALE};

pub(super) fn publish_tailnet(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.follow_plugins(window, cx);
            shell.plugins.host.as_ref().unwrap().update(cx, |host, cx| {
                host.plugins = plugins(&Json::Null).collect();
                host.answers.insert(
                    (TAILSCALE.into(), "section".into()),
                    flea::jsondoc::parse(MACHINES).unwrap(),
                );
                cx.notify();
            });
        });
    });
    frame(cx);
}

fn painted(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, f32)> {
    producer(shell, cx).read_with(cx, |producer, _| {
        producer
            .laid
            .borrow()
            .rows
            .iter()
            .map(|row| (row.label.clone(), row.rect.y))
            .collect()
    })
}

#[gpui::test]
fn rail_plugins_and_late_drives_publish_together(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(SETTINGS, cx);
    publish_tailnet(&shell, &mut cx);
    service.answer("gio", 0, "");
    frame(&mut cx);
    let before = painted(&shell, &mut cx);
    assert!(before.iter().any(|(label, _)| label == "My Work"));
    assert!(!before.iter().any(|(label, _)| label == "nas"));

    service.answer("lsblk", 0, BLOCKS);
    frame(&mut cx);
    let after = painted(&shell, &mut cx);
    assert!(after.starts_with(&before));
    let devices = after
        .iter()
        .position(|(label, _)| label == "Archive")
        .unwrap();
    let plugin = after.iter().position(|(label, _)| label == "nas").unwrap();
    assert!(devices < plugin);
}

#[gpui::test]
fn rail_plugins_publish_when_startup_deadline_passes_without_an_answer(cx: &mut TestAppContext) {
    let (shell, _, mut cx) = open("{}", cx);
    publish_tailnet(&shell, &mut cx);
    cx.advance_clock(Duration::from_millis(SETTLE_MS - 1));
    frame(&mut cx);
    assert!(!labels(&shell, &mut cx).iter().any(|label| label == "nas"));

    cx.advance_clock(Duration::from_millis(1));
    frame(&mut cx);
    assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));
}

#[gpui::test]
fn rail_late_network_and_phone_publish_above_plugins(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(SETTINGS, cx);
    let (_answer, probe) = crate::window::network::seed::Probe::fixture();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let join = shell.rail.as_mut().unwrap();
            (join.network, join.network_seed) = (None, Some(probe));
            shell.ensure_network(window, cx);
        });
    });
    publish_tailnet(&shell, &mut cx);
    service.answer("lsblk", 0, BLOCKS);
    frame(&mut cx);
    let before = painted(&shell, &mut cx);
    for label in ["NAS share", "Archive", "Pixel 8", "nas"] {
        assert!(!before.iter().any(|(shown, _)| shown == label));
    }

    service.answer(
        "gio",
        0,
        &format!("{PHONE}\nMount(1): NAS share -> smb://nas/media/\n"),
    );
    frame(&mut cx);
    let after = painted(&shell, &mut cx);
    assert!(after.starts_with(&before));
    let names: Vec<_> = after.iter().map(|(label, _)| label.as_str()).collect();
    let labels = ["NAS share", "Archive", "Pixel 8", "nas"];
    assert!(labels.windows(2).all(|pair| {
        names.iter().position(|name| *name == pair[0]).unwrap()
            < names.iter().position(|name| *name == pair[1]).unwrap()
    }));
}

#[gpui::test]
fn rail_late_phone_holds_plugins_but_leaves_drives_visible(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(r#"{"places":{"showNetwork":false}}"#, cx);
    publish_tailnet(&shell, &mut cx);
    service.answer("lsblk", 0, BLOCKS);
    frame(&mut cx);
    let before = painted(&shell, &mut cx);
    assert!(before.iter().any(|(label, _)| label == "Archive"));
    assert!(!before.iter().any(|(label, _)| label == "nas"));

    service.answer("gio", 0, PHONE);
    frame(&mut cx);
    let after = painted(&shell, &mut cx);
    assert!(after.starts_with(&before));
    assert!(after.iter().any(|(label, _)| label == "Pixel 8"));
    assert!(after.iter().any(|(label, _)| label == "nas"));
}

#[gpui::test]
fn rail_plugins_do_not_wait_for_a_disabled_device_section(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(r#"{"places":{"showDevices":false}}"#, cx);
    publish_tailnet(&shell, &mut cx);
    service.answer("gio", 0, "");
    frame(&mut cx);
    assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));

    // Devices switched on while its first answer is still out must not take the visible rows away.
    let shown = flea::jsondoc::parse("{}").unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&shown, cx));
    frame(&mut cx);
    assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));
}

#[gpui::test]
fn rail_plugins_show_after_empty_devices_and_stay_visible_through_a_hotplug(
    cx: &mut TestAppContext,
) {
    use crate::g2::device_rail::watch::WakeKind;

    let (shell, service, mut cx) = open("{}", cx);
    publish_tailnet(&shell, &mut cx);
    service.answer("gio", 0, "");
    service.answer("lsblk", 0, r#"{"blockdevices":[]}"#);
    frame(&mut cx);
    assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));
    source(&shell, &mut cx).update(&mut cx, |source, cx| {
        source.on_watch_wake(WakeKind::ALL, cx)
    });
    frame(&mut cx);
    assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));
    service.answer("lsblk", 1, BLOCKS);
    service.answer("gio", 1, "");
    frame(&mut cx);
    assert!(labels(&shell, &mut cx)
        .iter()
        .any(|label| label == "Archive"));
    assert!(labels(&shell, &mut cx).iter().any(|label| label == "nas"));
}
