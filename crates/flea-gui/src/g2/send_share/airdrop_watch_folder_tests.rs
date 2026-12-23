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
    open_settled(cx, owner);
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
    open_settled(cx, owner);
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
    let (other, reader) = (windows[0].0, windows[1].0);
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
    assert_reconciled(cx, reader, folder, true);
    pick(cx, reader, "off");
    wait_for_release(cx, reader, other);
    tick_watch(cx);
    assert_reconciled(cx, reader, folder, false);
    assert_eq!(cached_folder(cx, reader).as_deref(), Some(folder));
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_held_status_preserves_the_audience_saved_folder(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "audience-with-held-status");
    let (owner, other) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    open_pane(cx, owner);
    assert_reconciled(cx, owner, root.join("old").to_str().unwrap(), false);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);

    fs::write(root.join("hold-status"), "").unwrap();
    owner
        .update(cx, |shell, window, cx| {
            shell.airdrop_status(false, window, cx)
        })
        .unwrap();
    until(cx, || root.join("status-held").exists());

    fs::write(root.join("folder"), folder).unwrap();
    pick(cx, owner, "contacts");
    until(cx, || count(&log, "receive --json") == 2);
    wait_for(cx, owner, |air| {
        air.queries.reading && air.queries.configured_dir() == Some(folder)
    });

    fs::remove_file(root.join("hold-status")).unwrap();
    wait_for(cx, owner, |air| !air.queries.reading);
    assert_eq!(cached_folder(cx, owner).as_deref(), Some(folder));
    pick(cx, owner, "off");
    wait_for_release(cx, owner, other);
    tick_watch(cx);
    assert_page_and_chooser(cx, owner, false, folder);
    assert_eq!(fs::read_to_string(root.join("folder")).unwrap(), folder);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_disable_suppresses_the_readers_saved_folder_status(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "reader-disabled-before-release");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    open_settled(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    open_pane(cx, reader);
    wait_for(cx, reader, |air| air.on() && !air.queries.reading);
    let full_status = count(&log, "status --json");
    let all_status = count(&log, "status ");

    for handle in [reader, owner] {
        handle
            .update(cx, |shell, window, cx| {
                shell.airdrop_plugin_changed(false, window, cx);
            })
            .unwrap();
    }
    wait_for_release(cx, owner, reader);
    tick_watch(cx);
    wait_for(cx, reader, |air| !air.queries.reading);
    assert_eq!(count(&log, "status --json"), full_status);
    assert_eq!(count(&log, "status "), all_status);

    reader
        .update(cx, |shell, window, cx| {
            shell.airdrop_plugin_changed(true, window, cx);
        })
        .unwrap();
    until(cx, || count(&log, "status --json") == full_status + 1);
    wait_for(cx, reader, |air| !air.queries.reading);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_disable_discards_queued_and_late_folder_reads(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "reader-disabled-with-held-status");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    open_settled(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    open_pane(cx, reader);
    wait_for(cx, reader, |air| air.on() && !air.queries.reading);

    fs::write(root.join("hold-status"), "").unwrap();
    reader
        .update(cx, |shell, window, cx| {
            shell.airdrop_status(false, window, cx);
            shell.airdrop_reconcile(window, cx);
        })
        .unwrap();
    until(cx, || root.join("status-held").exists());
    let all_status = count(&log, "status ");

    for handle in [reader, owner] {
        handle
            .update(cx, |shell, window, cx| {
                shell.airdrop_plugin_changed(false, window, cx);
            })
            .unwrap();
    }
    wait_for_release(cx, owner, reader);
    fs::remove_file(root.join("hold-status")).unwrap();
    wait_for(cx, reader, |air| !air.queries.reading);
    tick_watch(cx);
    assert_eq!(count(&log, "status "), all_status);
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
    open_settled(cx, owner);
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

#[gpui::test]
fn plugin_settings_owner_tick_reconciles_a_deferred_saved_folder(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "owner-deferred-saved-folder");
    let (owner, other) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let old = root.join("old");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    open_pane(cx, owner);
    assert_reconciled(cx, owner, old.to_str().unwrap(), false);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    assert_reconciled(cx, owner, old.to_str().unwrap(), true);
    fs::write(root.join("folder"), folder).unwrap();
    owner
        .update(cx, |shell, _, _| {
            shell.menu.providers.airdrop.queries.reconcile_saved = true;
        })
        .unwrap();
    tick_watch(cx);
    wait_for(cx, owner, |air| {
        !air.queries.reading && air.queries.configured_dir() == Some(folder)
    });
    pick(cx, owner, "off");
    wait_for_release(cx, owner, other);
    tick_watch(cx);
    assert_reconciled(cx, owner, folder, false);
    clean_fixture(root);
}
