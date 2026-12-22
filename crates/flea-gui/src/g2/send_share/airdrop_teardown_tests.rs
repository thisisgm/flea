use super::*;

fn hold_radio_exit(cx: &mut TestAppContext, tag: &str) -> (PathBuf, WindowHandle<Shell>) {
    let (root, windows) = fixture(cx, tag);
    let window = windows[0].0;
    fs::write(root.join("hold-radio-exit"), "").unwrap();
    open_settled(cx, window);
    pick(cx, window, "everyone");
    until(cx, || count(&root.join("argv.log"), "receive --json") == 1);
    pick(cx, window, "off");
    until(cx, || root.join("radio-exiting").exists());
    assert!(!page(cx, window).receiving);
    (root, window)
}

fn release_sample_after_exit(cx: &mut TestAppContext, root: &Path, window: WindowHandle<Shell>) {
    until(cx, || root.join("probe-sampled").is_file());
    assert!(!root.join("probe-replied").exists());
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    wait_for(cx, window, |air| !air.transitioning());
    fs::remove_file(root.join("hold")).unwrap();
}

#[gpui::test]
fn plugin_settings_everyone_survives_a_reply_sampled_before_exit(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-late-audience");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    pick(cx, window, "everyone");
    release_sample_after_exit(cx, &root, window);

    let log = root.join("argv.log");
    until(cx, || count(&log, "receive --json") == 2);
    assert_eq!(count(&log, "radio up"), 2);
    assert_eq!(count(&log, "status --receiver-only"), 3);
    assert!(page(cx, window).receiving);
    assert_eq!(page(cx, window).audience, "everyone");
    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_folder_edit_ignores_a_reply_sampled_before_exit(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-late-folder");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    let folder = root.join("new");
    confirm_folder(cx, window, &folder);
    release_sample_after_exit(cx, &root, window);

    wait_for(cx, window, |air| {
        air.edit.is_none() && air.queries.configured_dir() == folder.to_str()
    });
    let log = root.join("argv.log");
    assert_eq!(count(&log, "radio up"), 1);
    assert!(!page(cx, window).receiving);
    assert_eq!(count(&log, "status --receiver-only"), 3);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_folder_during_off_teardown_refreshes_on_exit(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-teardown-folder");
    let folder = root.join("new");
    let folder_name = folder.to_str().unwrap();
    confirm_folder(cx, window, &folder);
    wait_for(cx, window, |air| {
        air.edit.is_none() && air.queries.configured_dir() == Some(folder_name)
    });
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    wait_for(cx, window, |air| !air.transitioning());
    assert_eq!(page(cx, window).folder, folder_name);
    assert!(!page(cx, window).receiving);
    assert_eq!(count(&root.join("argv.log"), "radio up"), 1);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_same_audience_during_off_teardown_restarts_receiving(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-teardown-audience");
    pick(cx, window, "everyone");
    wait_for(cx, window, |air| air.edit.is_none());
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    let log = root.join("argv.log");
    until(cx, || count(&log, "receive --json") == 2);
    assert_eq!(count(&log, "radio up"), 2);
    assert!(page(cx, window).receiving);
    assert_eq!(page(cx, window).audience, "everyone");
    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    clean_fixture(root);
}

fn hold_standalone_stop(cx: &mut TestAppContext, tag: &str) -> (PathBuf, WindowHandle<Shell>) {
    let (root, windows) = fixture(cx, tag);
    let window = windows[0].0;
    fs::write(root.join("hold-stop"), "").unwrap();
    open_pane(cx, window);
    wait_for(cx, window, |air| air.external_receiver());
    pick(cx, window, "off");
    until(cx, || count(&root.join("argv.log"), "receive stop ") == 1);
    fs::write(root.join("hold"), "").unwrap();
    (root, window)
}

fn release_standalone_sample(cx: &mut TestAppContext, root: &Path, window: WindowHandle<Shell>) {
    until(cx, || root.join("probe-sampled").exists());
    assert!(!root.join("probe-replied").exists());
    fs::remove_file(root.join("hold-stop")).unwrap();
    wait_for(cx, window, |air| !air.transitioning());
    fs::remove_file(root.join("hold")).unwrap();
}

#[gpui::test]
fn plugin_settings_folder_only_survives_a_late_standalone_sample(cx: &mut TestAppContext) {
    let (root, window) = hold_standalone_stop(cx, "standalone-late-folder");
    let folder = root.join("new");
    confirm_folder(cx, window, &folder);
    release_standalone_sample(cx, &root, window);

    wait_for(cx, window, |air| {
        air.edit.is_none() && air.queries.configured_dir() == folder.to_str()
    });
    let log = root.join("argv.log");
    assert_eq!(count(&log, "status --receiver-only"), 2);
    assert_eq!(count(&log, "receive stop "), 1);
    assert_eq!(count(&log, "radio up"), 0);
    assert!(!page(cx, window).receiving);
    assert_eq!(page(cx, window).folder, folder.to_str().unwrap());
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_everyone_survives_a_late_standalone_sample(cx: &mut TestAppContext) {
    let (root, window) = hold_standalone_stop(cx, "standalone-late-audience");
    pick(cx, window, "everyone");
    release_standalone_sample(cx, &root, window);

    let log = root.join("argv.log");
    until(cx, || count(&log, "receive --json") == 1);
    assert_eq!(count(&log, "status --receiver-only"), 2);
    assert_eq!(count(&log, "receive stop "), 1);
    assert_eq!(count(&log, "radio up"), 1);
    assert!(page(cx, window).receiving);
    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_off_cancels_a_standalone_probe_retry(cx: &mut TestAppContext) {
    let (root, window) = hold_standalone_stop(cx, "standalone-cancel-retry");
    fs::write(root.join("hold-retry"), "").unwrap();
    pick(cx, window, "everyone");
    release_standalone_sample(cx, &root, window);
    until(cx, || root.join("retry-sampled").exists());

    pick(cx, window, "off");
    let log = root.join("argv.log");
    until(cx, || count(&log, "status --receiver-only") == 3);
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::remove_file(root.join("hold-retry")).unwrap();
    // Both the cancelled retry probe and the off probe were blocked on hold-retry; wait for both to finish touching root.
    until(cx, || count(&root.join("probe-replied"), "replied") == 2);
    wait_for(cx, window, |air| air.edit.is_none() && !air.transitioning());
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.menu.providers.airdrop.runs(Proc::Radio), 0);
        })
        .unwrap();
    assert_eq!(count(&log, "receive stop "), 1);
    assert_eq!(count(&log, "radio up"), 0);
    assert!(!page(cx, window).receiving);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_late_config_updates_the_folder_without_restoring_receiving(
    cx: &mut TestAppContext,
) {
    let (root, window) = hold_radio_exit(cx, "pane-late-folder-write");
    fs::write(root.join("hold-config"), "").unwrap();
    let folder = root.join("new");
    let folder_name = folder.to_str().unwrap();
    confirm_folder(cx, window, &folder);
    until(cx, || root.join("config-held").exists());
    wait_for(cx, window, |air| air.edit.is_none());
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    wait_for(cx, window, |air| !air.transitioning());
    assert_eq!(page(cx, window).folder, root.join("old").to_str().unwrap());
    fs::remove_file(root.join("hold-config")).unwrap();

    wait_for(cx, window, |air| {
        air.queries.pending_dir.is_none() && air.queries.configured_dir() == Some(folder_name)
    });
    assert!(!page(cx, window).receiving);
    assert_eq!(page(cx, window).folder, folder_name);
    assert_folder_effect(cx, window, folder_name);
    clean_fixture(root);
}

fn assert_folder_effect(cx: &mut TestAppContext, window: WindowHandle<Shell>, folder: &str) {
    use crate::g2::plugin_settings::seam::Effect;
    use flea::ui_logic_plugin_settings::airdrop::FOLDER_ID;
    use std::{cell::RefCell, rc::Rc};

    let chosen = Rc::new(RefCell::new(None));
    let capture = chosen.clone();
    let _subscription = window
        .update(cx, |shell, _, cx| {
            let pane = shell.settings.plugins.pane.take().unwrap();
            // Observe the chooser request without launching a native dialog from the test.
            shell.settings = Default::default();
            let subscription = cx.subscribe(&pane, move |_, _, effect: &Effect, _| {
                capture.replace(Some(effect.clone()));
            });
            pane.update(cx, |pane, cx| {
                pane.open_at(builtin::AIRDROP, FOLDER_ID, cx);
                pane.key(Key::Enter, cx);
            });
            shell.settings.plugins.pane = Some(pane);
            subscription
        })
        .unwrap();
    assert_eq!(*chosen.borrow(), Some(Effect::AirdropFolder(folder.into())));
}

fn hold_shared_stop(
    cx: &mut TestAppContext,
    tag: &str,
) -> (PathBuf, WindowHandle<Shell>, WindowHandle<Shell>) {
    let (root, windows) = fixture(cx, tag);
    let (owner, reader) = (windows[0].0, windows[1].0);
    fs::write(root.join("hold-radio-exit"), "").unwrap();
    open_settled(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&root.join("argv.log"), "receive --json") == 1);
    open_pane(cx, reader);
    wait_for(cx, reader, AirDrop::on);
    pick(cx, reader, "off");
    until(cx, || root.join("machine/airdrop.stop").exists());
    cx.executor().advance_clock(Duration::from_secs(1));
    until(cx, || {
        root.join("radio-exiting").exists()
            && fs::read_to_string(root.join("machine/airdrop.state"))
                .is_ok_and(|body| body.lines().nth(1) == Some("stopping"))
    });
    (root, owner, reader)
}

fn release_shared_stop(cx: &mut TestAppContext, root: &Path, reader: WindowHandle<Shell>) {
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    wait_for(cx, reader, |air| !air.shared.probe().seen().has_owner());
}

#[gpui::test]
fn plugin_settings_reader_waits_to_start_while_the_owner_stops(cx: &mut TestAppContext) {
    let (root, _, reader) = hold_shared_stop(cx, "reader-waits-for-stopping-owner");
    pick(cx, reader, "everyone");
    wait_for(cx, reader, AirDrop::waits);
    assert!(root.join("probe-sampled").exists());
    let log = root.join("argv.log");
    assert_eq!(count(&log, "radio up"), 1);
    release_shared_stop(cx, &root, reader);

    cx.executor().advance_clock(Duration::from_secs(1));
    until(cx, || count(&log, "receive --json") == 2);
    assert_eq!(count(&log, "radio up"), 2);
    assert_eq!(count(&log, "receive stop "), 0);
    assert!(page(cx, reader).receiving);
    assert_eq!(page(cx, reader).audience, "everyone");
    pick(cx, reader, "off");
    wait_for(cx, reader, |air| !air.transitioning());
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_saves_only_the_folder_while_the_owner_stops(cx: &mut TestAppContext) {
    let (root, _, reader) = hold_shared_stop(cx, "reader-folder-during-stop");
    let folder = root.join("new");
    confirm_folder(cx, reader, &folder);
    wait_for(cx, reader, |air| {
        air.edit.is_none() && air.queries.configured_dir() == folder.to_str()
    });
    assert!(root.join("probe-sampled").exists());
    assert!(!page(cx, reader).receiving);
    assert_eq!(page(cx, reader).folder, folder.to_str().unwrap());
    release_shared_stop(cx, &root, reader);

    let log = root.join("argv.log");
    assert_eq!(count(&log, "radio up"), 1);
    assert_eq!(count(&log, "receive stop "), 0);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_retries_a_sample_after_the_owner_releases(cx: &mut TestAppContext) {
    let (root, _, reader) = hold_shared_stop(cx, "reader-folder-after-release");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    let folder = root.join("new");
    confirm_folder(cx, reader, &folder);
    until(cx, || root.join("probe-sampled").exists());
    assert!(!root.join("probe-replied").exists());
    release_shared_stop(cx, &root, reader);
    fs::remove_file(root.join("hold")).unwrap();
    wait_for(cx, reader, |air| {
        air.edit.is_none() && air.queries.configured_dir() == folder.to_str()
    });
    let log = root.join("argv.log");
    assert_eq!(count(&log, "status --receiver-only"), 3);
    assert_eq!(count(&log, "radio up"), 1);
    assert_eq!(count(&log, "receive stop "), 0);
    assert!(!page(cx, reader).receiving);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_discards_status_from_before_the_owner_restarts(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "reader-status-after-restart");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let state = root.join("machine/airdrop.state");
    let old = root.join("old");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    open_settled(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || {
        count(&log, "receive --json") == 1
            && fs::read_to_string(&state).is_ok_and(|body| body.lines().nth(1) == Some("on"))
    });
    let first = fs::read_to_string(&state).unwrap();
    assert_eq!(page(cx, owner).folder, old.to_str().unwrap());

    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    confirm_folder(cx, owner, &new);
    until(cx, || {
        count(&log, "status --receiver-only") == 2
            && fs::read_to_string(root.join("folder")).is_ok_and(|saved| saved.trim() == folder)
    });
    fs::write(root.join("hold-status"), "").unwrap();
    open_pane(cx, reader);
    until(cx, || root.join("status-held").exists());
    assert_eq!(fs::read_to_string(&state).unwrap(), first);
    assert!(!root.join("probe-replied").exists());

    fs::remove_file(root.join("hold")).unwrap();
    let receive = format!("receive --json --dir {folder} --audience everyone");
    until(cx, || {
        fs::read_to_string(&log).is_ok_and(|argv| argv.lines().any(|line| line == receive))
            && fs::read_to_string(&state).is_ok_and(|body| {
                let mut lines = body.lines();
                lines.next() != first.lines().next() && lines.next() == Some("on")
            })
    });
    assert_eq!(count(&log, "receive --json"), 2);
    fs::remove_file(root.join("hold-status")).unwrap();

    wait_for(cx, reader, |air| air.on() && !air.external_receiver());
    assert!(page(cx, reader).receiving);
    assert_eq!(page(cx, reader).folder, folder);
    assert_folder_effect(cx, reader, folder);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(page(cx, reader).receiving);
    assert_eq!(page(cx, reader).folder, folder);
    assert_folder_effect(cx, reader, folder);

    pick(cx, owner, "off");
    wait_for(cx, owner, |air| !air.transitioning());
    clean_fixture(root);
}
