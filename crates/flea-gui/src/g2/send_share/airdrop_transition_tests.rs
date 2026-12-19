use super::*;
use crate::backend::Event;
use flea::ui_logic_plugin_settings::{builtin, wire};
use flea::ui_logic_send_share::airdrop::status;

fn until(cx: &mut TestAppContext, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !condition() {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "the CLI never reached the expected state"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.run_until_parked();
}

#[gpui::test]
fn a_window_that_opened_settings_while_off_replaces_the_live_owner(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (root, windows) = two_windows(cx, "audience");
    let log = root.join("argv.log");
    let active = root.join("active");
    windows[1]
        .0
        .update(cx, |shell, window, cx| {
            shell.settings.plugins.airdrop_enabled = true;
            shell.airdrop_settings_shown(window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "doctor ") == 1);
    assert_eq!(radio_of(cx, &windows[1].0), (Radio::Off, false));
    windows[0]
        .0
        .update(cx, |shell, window, cx| {
            shell.airdrop_receiving("everyone", active.to_str().unwrap(), window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "receive ") == 1);
    assert_eq!(radio_of(cx, &windows[1].0), (Radio::Off, false));

    windows[1]
        .0
        .update(cx, |shell, window, cx| {
            shell.airdrop_receiving("contacts", "/stale-folder", window, cx);
        })
        .unwrap();
    assert_takeover(cx, &root, &windows, 2, active.to_str().unwrap());
}

#[gpui::test]
fn a_folder_edit_keeps_the_new_live_audience_between_reader_ticks(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (root, windows) = two_windows(cx, "folder-race");
    let log = root.join("argv.log");
    let folder = root.to_str().unwrap();
    windows[0]
        .0
        .update(cx, |shell, window, cx| {
            shell.airdrop_receiving("everyone", folder, window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "receive ") == 1);
    windows[1].0.update(cx, |shell, window, cx| {
        shell.airdrop_turn_on(0, folder, window, cx);
        shell.menu.providers.airdrop.status = status(
            r#"{"event":"status","receiving":true,"audience":"everyone","dir":"/stale-folder"}"#,
        );
    }).unwrap();
    cx.run_until_parked();
    assert_eq!(radio_of(cx, &windows[1].0), (Radio::Off, true));

    windows[0]
        .0
        .update(cx, |shell, window, cx| {
            shell.airdrop_receiving("contacts", folder, window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "receive ") == 2);
    let next = root.join("next");
    windows[1]
        .0
        .update(cx, |shell, window, cx| {
            let air = &shell.menu.providers.airdrop;
            assert_eq!(air.status.as_ref().unwrap().audience, "everyone");
            shell.airdrop_reconfigure(next.to_str().unwrap(), window, cx);
        })
        .unwrap();
    assert_takeover(cx, &root, &windows, 3, next.to_str().unwrap());
}

fn assert_takeover(
    cx: &mut TestAppContext,
    root: &std::path::Path,
    windows: &Windows,
    runs: usize,
    folder: &str,
) {
    let log = root.join("argv.log");
    until(cx, || root.join("machine/airdrop.stop").is_file());
    assert_eq!(count(&log, "radio up"), runs - 1);
    for _ in 0..12 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(100));
        if count(&log, "receive ") == runs {
            break;
        }
    }
    assert_eq!(radio_of(cx, &windows[0].0).0, Radio::Off);
    assert_eq!(radio_of(cx, &windows[1].0).0, Radio::On);
    let log = std::fs::read_to_string(log).unwrap();
    let receivers: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("receive "))
        .collect();
    assert_eq!(receivers.len(), runs, "{log}");
    let last = receivers[runs - 1];
    assert!(
        last.ends_with(&format!("--dir {folder} --audience contacts")),
        "{log}"
    );
    assert!(log
        .lines()
        .any(|line| line.starts_with("radio up") && line.ends_with("--retry-busy")));
    assert!(!root.join("machine/airdrop.stop").exists());
    windows[1]
        .0
        .update(cx, |shell, window, cx| {
            shell.airdrop_receiving("off", folder, window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn enabling_in_open_plugins_probes_once_after_host_confirmation(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (root, cli, log) = stand_in("enable");
    let script = format!(
        r#"#!/bin/sh
echo "$*" >> '{}'
case "$1" in
    status) echo '{{"event":"status","receiving":false,"audience":"everyone","name":"test"}}' ;;
    doctor) echo '{{"event":"doctor","ready":true,"hardware":true,"status":"tested","device":"8086:2725","missing":[]}}' ;;
esac
"#,
        log.display()
    );
    std::fs::write(&cli, script).unwrap();
    let host = cx.update(crate::g2::plugins::service);
    let (backend, _requests) = Backend::test_channel();
    let output = backend.test_output();
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    let (backend, _lines) = Backend::test_lines();
    let shell = cx.add_window(|_, cx| shell_with(backend, cx));
    shell
        .update(cx, |shell, window, cx| {
            shell.menu.providers.airdrop.facts(&cli);
            shell.open_settings(window, cx);
            let panel = shell.settings.panel.clone().unwrap();
            panel.update(cx, |view, _| view.panel.show_section("plugins"));
            shell.sync_settings(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert!(!log.exists(), "disabled AirDrop must not run the CLI");
    let mut plugin = builtin::plugins(&flea::jsondoc::Json::Null)
        .find(|p| p.manifest.id == builtin::AIRDROP)
        .unwrap();
    assert!(!plugin.enabled);
    plugin.enabled = true;
    let listing = wire::listing_line(&wire::Listing {
        id: 1,
        plugins: vec![plugin],
    });
    output.try_send(Event::Plugins(listing.clone())).unwrap();
    until(cx, || count(&log, "doctor ") == 1);
    output.try_send(Event::Plugins(listing)).unwrap();
    cx.run_until_parked();
    assert_eq!(count(&log, "status "), 1);
    shell
        .update(cx, |shell, _, cx| {
            let facts = shell
                .settings
                .plugins
                .pane
                .as_ref()
                .unwrap()
                .read(cx)
                .page()
                .airdrop_facts();
            assert!(facts.adapter.ready());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn stop_bypasses_held_status_and_discards_repeated_menu_reads(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (root, cli, log) = stand_in("status");
    let script = format!(
        r#"#!/bin/sh
echo "$*" >> '{root}/argv.log'
case "$1" in
    status)
        for i in $(seq 1 300); do
            [ -e '{root}/release' ] && break
            sleep 0.01
        done
        echo '{{"event":"status","receiving":false,"dir":"/new","configured_dir":"/new"}}' ;;
    receive) echo '{{"event":"receiver_state","state":"stopped"}}' ;;
esac
"#,
        root = root.display()
    );
    std::fs::write(&cli, script).unwrap();
    let (backend, _lines) = Backend::test_lines();
    let shell = cx.add_window(|_, cx| shell_with(backend, cx));
    shell
        .update(cx, |shell, window, cx| {
            let air = &mut shell.menu.providers.airdrop;
            air.facts(&cli);
            air.status = status(
                r#"{"event":"status","receiving":true,"dir":"/active","configured_dir":"/new"}"#,
            );
            assert_eq!(air.page("/new", "host").folder, "/active");
            shell.settings.plugins.airdrop_enabled = true;
            shell.airdrop_status(false, window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "status ") == 1);
    shell
        .update(cx, |shell, window, cx| {
            for _ in 0..40 {
                shell.airdrop_status(false, window, cx);
            }
            shell.airdrop_receiving("off", "/active", window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "receive stop ") == 1);
    assert_eq!(count(&log, "status "), 1);
    std::fs::write(root.join("release"), "").unwrap();
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(count(&log, "status "), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn changing_the_active_folder_restarts_receive_with_the_new_destination(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (root, cli, log) = stand_in("folder");
    let old = root.join("old");
    let new = root.join("new");
    std::fs::create_dir(&old).unwrap();
    std::fs::create_dir(&new).unwrap();
    let script = format!(
        r#"#!/bin/sh
echo "$*" >> '{log}'
case "$1" in
    radio) echo '{{"event":"ready","interface":"awdl0"}}'; exec sleep 10 ;;
    receive)
        while [ "$1" != "--dir" ]; do shift; done
        touch "$2/accepted"
        exec sleep 10 ;;
esac
"#,
        log = log.display(),
    );
    std::fs::write(&cli, script).unwrap();
    let (backend, _lines) = Backend::test_lines();
    let shell = cx.add_window(|_, cx| shell_with(backend, cx));
    shell
        .update(cx, |shell, window, cx| {
            let air = &mut shell.menu.providers.airdrop;
            air.facts(&cli);
            air.adapter = ready();
            air.shared = Shared::queued(root.join("machine"));
            shell.airdrop_receiving("everyone", &old.to_string_lossy(), window, cx);
        })
        .unwrap();
    until(cx, || old.join("accepted").exists());
    shell
        .update(cx, |shell, window, cx| {
            assert_eq!(
                shell.menu.providers.airdrop.page("/saved", "host").folder,
                old.to_string_lossy()
            );
            shell.airdrop_reconfigure(&new.to_string_lossy(), window, cx);
        })
        .unwrap();
    until(cx, || new.join("accepted").exists());
    shell
        .update(cx, |shell, window, cx| {
            let page = shell.menu.providers.airdrop.page("/saved", "host");
            assert_eq!(page.folder, new.to_string_lossy());
            assert_eq!(page.audience, "everyone");
            shell.airdrop_receiving("off", &new.to_string_lossy(), window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(count(&log, "radio up"), 2);
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn replacing_a_standalone_receiver_waits_for_stop_confirmation(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (root, cli, log) = stand_in("standalone");
    let script = format!(
        r#"#!/bin/sh
echo "$*" >> '{root}/argv.log'
case "$1 $2" in
    'status --receiver-only') echo '{{"event":"status","receiving":true,"audience":"everyone","dir":"/active"}}' ;;
    'receive stop')
        for i in $(seq 1 300); do
            if [ -e '{root}/release' ]; then
                echo '{{"event":"receiver_state","state":"stopped"}}'
                exit 0
            fi
            sleep 0.01
        done
        exit 1 ;;
    'radio up') echo '{{"event":"ready","interface":"awdl0"}}'; exec sleep 10 ;;
    'receive --json') exec sleep 10 ;;
esac
"#,
        root = root.display()
    );
    std::fs::write(&cli, script).unwrap();
    let (backend, _lines) = Backend::test_lines();
    let shell = cx.add_window(|_, cx| shell_with(backend, cx));
    shell
        .update(cx, |shell, window, cx| {
            let air = &mut shell.menu.providers.airdrop;
            air.facts(&cli);
            air.adapter = ready();
            air.status = status(
                r#"{"event":"status","receiving":true,"audience":"everyone","dir":"/active"}"#,
            );
            shell.airdrop_receiving("contacts", &root.to_string_lossy(), window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "receive stop ") == 1);
    assert_eq!(count(&log, "radio up"), 0);
    std::fs::write(root.join("release"), "").unwrap();
    until(cx, || count(&log, "receive --json") == 1);
    assert!(std::fs::read_to_string(&log)
        .unwrap()
        .contains("--audience contacts"));
    shell
        .update(cx, |shell, window, cx| {
            shell.airdrop_receiving("off", &root.to_string_lossy(), window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    let _ = std::fs::remove_dir_all(&root);
}

#[path = "airdrop_stop_tests.rs"]
mod off;

#[path = "airdrop_pane_tests.rs"]
mod pane;
