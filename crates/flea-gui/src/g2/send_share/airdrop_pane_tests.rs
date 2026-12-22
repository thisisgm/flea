use super::*;
use crate::g2::plugin_settings::page::Key;
use crate::g2::send_share::airdrop::AirDrop;
use flea::ui_logic_plugin_settings::airdrop::{Page, RECEIVING, RECEIVING_ID};
use gpui::WindowHandle;
use std::{fs, path::Path};

#[path = "airdrop_pane_fixture_tests.rs"]
mod pane_fixture;
use pane_fixture::fixture;

fn open_pane(cx: &mut TestAppContext, window: WindowHandle<Shell>) {
    let mut plugin = builtin::plugins(&flea::jsondoc::Json::Null)
        .find(|p| p.manifest.id == builtin::AIRDROP)
        .unwrap();
    plugin.enabled = true;
    let listing = wire::listing_line(&wire::Listing {
        id: 1,
        plugins: vec![plugin],
    });
    window
        .update(cx, |shell, window, cx| {
            shell.settings.plugins.airdrop_enabled = true;
            shell.open_settings(window, cx);
            let panel = shell.settings.panel.clone().unwrap();
            panel.update(cx, |view, _| view.panel.show_section("plugins"));
            shell.sync_settings(window, cx);
            shell.settings_plugins_reply(&listing, cx);
            let pane = shell.settings.plugins.pane.as_ref().unwrap();
            pane.update(cx, |pane, cx| {
                pane.open_at(builtin::AIRDROP, RECEIVING_ID, cx)
            });
        })
        .unwrap();
    cx.run_until_parked();
}

// A status read that crosses this window's own Receiving On is read again, so the opening read lands before that On.
fn open_settled(cx: &mut TestAppContext, window: WindowHandle<Shell>) {
    open_pane(cx, window);
    wait_for(cx, window, |air| {
        !air.queries.reading && air.queries.configured_dir().is_some()
    });
}

fn page(cx: &mut TestAppContext, window: WindowHandle<Shell>) -> Page {
    window
        .update(cx, |shell, _, cx| {
            shell
                .settings
                .plugins
                .pane
                .as_ref()
                .unwrap()
                .read(cx)
                .page()
                .airdrop_facts()
                .clone()
        })
        .unwrap()
}

fn pick(cx: &mut TestAppContext, window: WindowHandle<Shell>, value: &str) {
    window
        .update(cx, |shell, _, cx| {
            shell
                .settings
                .plugins
                .pane
                .as_ref()
                .unwrap()
                .update(cx, |pane, cx| {
                    let index = pane
                        .page()
                        .rows()
                        .iter()
                        .position(|row| row.id() == RECEIVING_ID)
                        .unwrap();
                    let option = RECEIVING
                        .iter()
                        .position(|choice| *choice == value)
                        .unwrap();
                    pane.pick_option(index, option, cx);
                });
        })
        .unwrap();
    cx.run_until_parked();
}

fn release_probe(cx: &mut TestAppContext, root: &Path) {
    fs::remove_file(root.join("hold")).unwrap();
    until(cx, || root.join("probe-replied").exists());
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for(
    cx: &mut TestAppContext,
    window: WindowHandle<Shell>,
    check: impl Fn(&AirDrop) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !window
        .update(cx, |shell, _, _| check(&shell.menu.providers.airdrop))
        .unwrap()
    {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the receiver did not settle");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn confirm_folder(cx: &mut TestAppContext, window: WindowHandle<Shell>, folder: &Path) {
    window
        .update(cx, |shell, window, cx| {
            shell.airdrop_reconfigure(folder.to_str().unwrap(), window, cx);
        })
        .unwrap();
}

fn clean_fixture(root: PathBuf) {
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    fs::remove_dir_all(root).unwrap();
}

#[gpui::test]
fn plugin_settings_off_cancels_an_on_waiting_for_receiver_status(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "pane-off-pending");
    let window = windows[0].0;
    open_pane(cx, window);
    assert!(!page(cx, window).receiving);
    fs::write(root.join("hold"), "").unwrap();

    pick(cx, window, "everyone");
    let log = root.join("argv.log");
    until(cx, || count(&log, "status --receiver-only") == 1);
    pick(cx, window, "off");
    release_probe(cx, &root);

    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.menu.providers.airdrop.runs(Proc::Radio), 0);
        })
        .unwrap();
    assert_eq!(count(&log, "radio up"), 0);
    assert!(!page(cx, window).receiving);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_off_stops_an_owner_missing_from_the_cached_page(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "pane-off-unseen");
    let (owner, reader) = (windows[0].0, windows[1].0);
    open_pane(cx, owner);
    open_pane(cx, reader);
    let log = root.join("argv.log");
    until(cx, || count(&log, "doctor ") == 2);

    pick(cx, owner, "everyone");
    until(cx, || {
        count(&log, "receive --json") == 1 && root.join("machine/airdrop.state").exists()
    });
    assert!(!page(cx, reader).receiving);
    pick(cx, reader, "off");
    until(cx, || root.join("machine/airdrop.stop").exists());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(radio_of(cx, &owner), (Radio::Off, false));
    assert_eq!(count(&log, "radio up"), 1);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_follows_an_audience_change_between_ticks(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "pane-reader-audience");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    open_settled(cx, owner);
    pick(cx, owner, "contacts");
    until(cx, || count(&log, "receive --json") == 1);
    open_pane(cx, reader);
    until(cx, || count(&log, "status --json") == 2);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !page(cx, reader).receiving {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the reader never saw the owner");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(page(cx, reader).audience, "contacts");

    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 2);
    assert_eq!(page(cx, reader).audience, "contacts");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(page(cx, reader).audience, "everyone");
    pick(cx, owner, "off");
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_off_keeps_a_confirmed_folder_without_restarting(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "pane-off-folder");
    let window = windows[0].0;
    let log = root.join("argv.log");
    open_settled(cx, window);
    pick(cx, window, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    let folder = root.join("new");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    fs::write(root.join("hold-config"), "").unwrap();
    confirm_folder(cx, window, &folder);
    until(cx, || {
        count(&log, "status --receiver-only") == 2 && root.join("config-held").exists()
    });
    assert_eq!(
        fs::read_to_string(root.join("folder")).unwrap().trim(),
        folder.to_str().unwrap()
    );

    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    fs::remove_file(root.join("hold-config")).unwrap();
    until(cx, || root.join("config-replied").exists());
    release_probe(cx, &root);
    assert!(!page(cx, window).receiving);
    assert_eq!(count(&log, "radio up"), 1);

    pick(cx, window, "contacts");
    until(cx, || {
        count(&log, "receive --json") == 2 && count(&log, "config set") == 3
    });
    let argv = fs::read_to_string(&log).unwrap();
    assert_eq!(
        argv.lines().rfind(|line| line.starts_with("config set")),
        Some("config set --audience contacts --json")
    );
    let expected = format!(
        "receive --json --dir {} --audience contacts",
        folder.display()
    );
    assert_eq!(
        argv.lines()
            .rfind(|line| line.starts_with("receive --json")),
        Some(expected.as_str())
    );
    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    window
        .update(cx, |shell, _, cx| {
            shell
                .settings
                .plugins
                .pane
                .as_ref()
                .unwrap()
                .update(cx, |pane, cx| {
                    pane.key(Key::Escape, cx);
                    pane.key(Key::Escape, cx);
                });
        })
        .unwrap();
    assert!(window
        .update(cx, |shell, _, _| !shell.settings.opened)
        .unwrap());
    open_pane(cx, window);
    until(cx, || count(&log, "status --json") >= 2);
    assert_eq!(
        fs::read_to_string(root.join("folder")).unwrap().trim(),
        folder.to_str().unwrap()
    );
    assert_eq!(page(cx, window).folder, folder.to_str().unwrap());
    assert!(!page(cx, window).receiving);
    assert_eq!(count(&log, "radio up"), 2);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_folder_and_audience_edits_share_a_pending_probe(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "pane-merge-edits");
    let window = windows[0].0;
    let log = root.join("argv.log");
    open_settled(cx, window);
    pick(cx, window, "everyone");
    until(cx, || count(&log, "receive --json") == 1);

    let folder = root.join("new");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    pick(cx, window, "contacts");
    until(cx, || count(&log, "status --receiver-only") == 2);
    confirm_folder(cx, window, &folder);
    release_probe(cx, &root);

    until(cx, || count(&log, "receive --json") == 2);
    let argv = fs::read_to_string(&log).unwrap();
    assert_eq!(count(&log, "status --receiver-only"), 2);
    assert!(
        argv.contains(&format!(
            "receive --json --dir {} --audience contacts",
            folder.display()
        )),
        "{argv}"
    );
    pick(cx, window, "off");
    clean_fixture(root);
}

#[path = "airdrop_teardown_tests.rs"]
mod teardown;

#[path = "airdrop_split_read_tests.rs"]
mod split_read;
