use super::*;

#[gpui::test]
fn plugin_settings_reader_watch_survives_a_restart(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "reader-watch-during-stop");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let old = root.join("old");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    fs::write(root.join("hold-radio-exit"), "").unwrap();
    open_pane(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    open_pane(cx, reader);
    wait_for(cx, reader, |air| air.on() && !air.queries.reading);
    assert_page_and_chooser(cx, reader, true, old.to_str().unwrap());

    confirm_folder(cx, owner, &new);
    wait_for_radio_exit(cx, &root);
    tick_watch(cx);
    wait_for(cx, reader, |air| !air.on());
    assert_eq!(count(&log, "status --json"), 2);

    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    until(cx, || count(&log, "receive --json") == 2);
    tick_watch(cx);
    assert_reconciled(cx, reader, folder, true);
    assert_eq!(count(&log, "status --json"), 3);
    pick(cx, owner, "off");
    wait_for_release(cx, owner, reader);
    tick_watch(cx);
    assert_reconciled(cx, reader, folder, false);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_read_ending_during_same_owner_stop_drops_the_saved_sample(
    cx: &mut TestAppContext,
) {
    let (root, windows) = fixture(cx, "reader-same-owner-stopping");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    fs::write(root.join("hold-radio-exit"), "").unwrap();
    open_pane(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);

    fs::write(root.join("hold-status"), "").unwrap();
    open_pane(cx, reader);
    until(cx, || root.join("status-held").exists());
    confirm_folder(cx, owner, &new);
    wait_for_radio_exit(cx, &root);
    fs::remove_file(root.join("hold-status")).unwrap();
    wait_for(cx, reader, |air| !air.queries.reading);
    assert!(cached_folder(cx, reader).is_none());
    tick_watch(cx);
    assert_eq!(count(&log, "status --json"), 2);

    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    until(cx, || count(&log, "receive --json") == 2);
    tick_watch(cx);
    assert_reconciled(cx, reader, folder, true);
    assert_eq!(count(&log, "status --json"), 3);
    pick(cx, owner, "off");
    wait_for_release(cx, owner, reader);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_audience_only_uses_the_saved_folder_even_with_a_stale_cache(
    cx: &mut TestAppContext,
) {
    let (root, windows) = fixture(cx, "audience-with-stale-folder");
    let reader = windows[1].0;
    let log = root.join("argv.log");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    open_pane(cx, reader);
    assert_reconciled(cx, reader, root.join("old").to_str().unwrap(), false);
    fs::write(root.join("folder"), folder).unwrap();
    pick(cx, reader, "contacts");
    until(cx, || {
        count(&log, "receive --json") == 1 && count(&log, "config set") == 1
    });
    let argv = fs::read_to_string(log).unwrap();
    assert!(argv
        .lines()
        .any(|line| line == "config set --audience contacts --json"));
    let receive = format!("receive --json --dir {folder} --audience contacts");
    assert!(argv.lines().any(|line| line == receive));
    assert_eq!(fs::read_to_string(root.join("folder")).unwrap(), folder);
    pick(cx, reader, "off");
    wait_for(cx, reader, |air| !air.transitioning());
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_reconciles_when_a_restart_and_off_both_land_between_ticks(
    cx: &mut TestAppContext,
) {
    let (root, windows) = fixture(cx, "reader-only-sees-off");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let new = root.join("new");
    open_pane(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    open_pane(cx, reader);
    assert_reconciled(cx, reader, root.join("old").to_str().unwrap(), true);
    confirm_folder(cx, owner, &new);
    until(cx, || count(&log, "receive --json") == 2);
    pick(cx, owner, "off");
    wait_for_release(cx, owner, reader);
    assert_page_and_chooser(cx, reader, true, root.join("old").to_str().unwrap());

    tick_watch(cx);
    assert_reconciled(cx, reader, new.to_str().unwrap(), false);
    assert_eq!(count(&log, "status --json"), 3);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_off_accepts_only_the_saved_part_of_a_stable_reply(
    cx: &mut TestAppContext,
) {
    let (root, windows) = fixture(cx, "reader-off-stable-reply");
    let reader = windows[1].0;
    let log = root.join("argv.log");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    fs::write(root.join("hold-stop"), "").unwrap();
    open_pane(cx, reader);
    assert_reconciled(cx, reader, root.join("old").to_str().unwrap(), true);

    fs::write(root.join("folder"), folder).unwrap();
    fs::write(root.join("hold-status"), "").unwrap();
    reader
        .update(cx, |shell, window, cx| {
            shell.airdrop_status(false, window, cx)
        })
        .unwrap();
    until(cx, || root.join("status-held").exists());
    pick(cx, reader, "off");
    until(cx, || count(&log, "receive stop ") == 1);
    fs::remove_file(root.join("hold-stop")).unwrap();
    wait_for(cx, reader, |air| !air.transitioning());
    fs::remove_file(root.join("hold-status")).unwrap();

    assert_reconciled(cx, reader, folder, false);
    assert_eq!(count(&log, "status --json"), 2);
    clean_fixture(root);
}
