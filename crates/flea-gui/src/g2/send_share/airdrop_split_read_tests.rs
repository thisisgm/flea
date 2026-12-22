use super::*;
use crate::g2::plugin_settings::seam::Effect;
use flea::ui_logic_plugin_settings::airdrop::FOLDER_ID;

fn assert_page_and_chooser(
    cx: &mut TestAppContext,
    reader: WindowHandle<Shell>,
    receiving: bool,
    folder: &str,
) {
    let facts = page(cx, reader);
    assert_eq!(facts.receiving, receiving);
    assert_eq!(facts.folder, folder);
    reader
        .update(cx, |shell, _, cx| {
            assert!(shell.settings.opened);
            shell
                .settings
                .plugins
                .pane
                .as_ref()
                .unwrap()
                .update(cx, |pane, cx| {
                    pane.open_at(builtin::AIRDROP, FOLDER_ID, cx);
                    assert_eq!(
                        pane.key_effect(Key::Enter),
                        Effect::AirdropFolder(folder.into())
                    );
                });
        })
        .unwrap();
}

enum SampleOrder {
    SavedFirst,
    LiveFirst,
}

#[derive(PartialEq, Eq)]
enum Finish {
    OwnerOffAfterRead,
    ReaderOffBeforeRead,
    OwnerOffDuringTeardown,
}

fn assert_split_read_revalidated(
    cx: &mut TestAppContext,
    order: SampleOrder,
    finish: Finish,
    tag: &str,
) {
    let (root, windows) = fixture(cx, tag);
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let state = root.join("machine/airdrop.state");
    let saved = root.join("folder");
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

    let held_status = match order {
        SampleOrder::SavedFirst => "hold-split-status",
        SampleOrder::LiveFirst => "hold-status",
    };
    if matches!(order, SampleOrder::LiveFirst) {
        fs::write(root.join("hold"), "").unwrap();
        confirm_folder(cx, owner, &new);
        until(cx, || {
            count(&log, "status --receiver-only") == 2
                && fs::read_to_string(&saved).is_ok_and(|dir| dir.trim() == folder)
        });
    }
    fs::write(root.join(held_status), "").unwrap();
    fs::write(root.join("hold-fresh-status"), "").unwrap();
    open_pane(cx, reader);
    match order {
        SampleOrder::SavedFirst => {
            until(cx, || {
                fs::read_to_string(root.join("split-status-held"))
                    .is_ok_and(|dir| Some(dir.trim()) == old.to_str())
            });
            confirm_folder(cx, owner, &new);
        }
        SampleOrder::LiveFirst => {
            until(cx, || root.join("status-held").exists());
            assert_eq!(fs::read_to_string(&state).unwrap(), first);
            if finish == Finish::OwnerOffDuringTeardown {
                fs::write(root.join("hold-radio-exit"), "").unwrap();
            }
            fs::remove_file(root.join("hold")).unwrap();
        }
    }
    let receive = format!("receive --json --dir {folder} --audience everyone");
    until(cx, || {
        fs::read_to_string(&saved).is_ok_and(|dir| dir.trim() == folder)
            && fs::read_to_string(&log).is_ok_and(|argv| argv.lines().any(|line| line == receive))
            && fs::read_to_string(&state).is_ok_and(|body| {
                body.lines().next() != first.lines().next() && body.lines().nth(1) == Some("on")
            })
    });
    assert_eq!(count(&log, "receive --json"), 2);
    if finish == Finish::OwnerOffDuringTeardown {
        pick(cx, owner, "off");
        wait_for_radio_exit(cx, &root);
        fs::remove_file(root.join(held_status)).unwrap();
        wait_for(cx, reader, |air| !air.queries.reading);
        assert!(cached_folder(cx, reader).is_none());
        tick_watch(cx);
        assert_eq!(count(&log, "status --json"), 2);

        fs::remove_file(root.join("hold-radio-exit")).unwrap();
        wait_for_release(cx, owner, reader);
        tick_watch(cx);
        until(cx, || root.join("fresh-status-held").exists());
        fs::remove_file(root.join("hold-fresh-status")).unwrap();
        assert_reconciled(cx, reader, folder, false);
        assert_eq!(count(&log, "status --json"), 3);
        assert_next_receive(cx, reader, &root, folder);
        clean_fixture(root);
        return;
    }
    fs::remove_file(root.join(held_status)).unwrap();

    until(cx, || root.join("fresh-status-held").exists());
    wait_for(cx, reader, |air| air.on() && !air.external_receiver());
    wait_for(cx, reader, |air| {
        air.queries.reading && air.queries.configured_dir().is_none()
    });
    assert_page_and_chooser(cx, reader, true, folder);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_page_and_chooser(cx, reader, true, folder);

    let reader_off = finish != Finish::OwnerOffAfterRead;
    if reader_off {
        pick(cx, reader, "off");
        until(cx, || root.join("machine/airdrop.stop").exists());
        assert!(!page(cx, reader).receiving);
    }
    if finish == Finish::ReaderOffBeforeRead {
        tick_watch(cx);
        wait_for_release(cx, owner, reader);
    }
    fs::remove_file(root.join("hold-fresh-status")).unwrap();
    assert_reconciled(cx, reader, folder, !reader_off);
    assert_eq!(count(&log, "status --json"), if reader_off { 4 } else { 3 });
    if !reader_off {
        pick(cx, owner, "off");
    }
    if finish != Finish::ReaderOffBeforeRead {
        tick_watch(cx);
        wait_for_release(cx, owner, reader);
    }
    tick_watch(cx);
    assert_reconciled(cx, reader, folder, false);
    if reader_off {
        assert_next_receive(cx, reader, &root, folder);
    }
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_revalidates_a_folder_sampled_before_restart(cx: &mut TestAppContext) {
    assert_split_read_revalidated(
        cx,
        SampleOrder::SavedFirst,
        Finish::OwnerOffAfterRead,
        "reader-saved-before-restart",
    );
}

#[gpui::test]
fn plugin_settings_reader_revalidates_config_after_a_stale_live_sample(cx: &mut TestAppContext) {
    assert_split_read_revalidated(
        cx,
        SampleOrder::LiveFirst,
        Finish::OwnerOffAfterRead,
        "reader-live-before-restart",
    );
}

#[gpui::test]
fn plugin_settings_reader_off_revalidates_saved_first_after_release(cx: &mut TestAppContext) {
    assert_split_read_revalidated(
        cx,
        SampleOrder::SavedFirst,
        Finish::ReaderOffBeforeRead,
        "reader-off-saved-first",
    );
}

#[gpui::test]
fn plugin_settings_reader_off_revalidates_live_first_after_release(cx: &mut TestAppContext) {
    assert_split_read_revalidated(
        cx,
        SampleOrder::LiveFirst,
        Finish::ReaderOffBeforeRead,
        "reader-off-live-first",
    );
}

#[gpui::test]
fn plugin_settings_owner_off_defers_a_crossed_read_until_release(cx: &mut TestAppContext) {
    assert_split_read_revalidated(
        cx,
        SampleOrder::LiveFirst,
        Finish::OwnerOffDuringTeardown,
        "owner-off-crossed-read",
    );
}

#[gpui::test]
fn plugin_settings_reader_refreshes_a_folder_change_between_ticks(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "reader-folder-between-ticks");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let old = root.join("old");
    let new = root.join("new");
    open_settled(cx, owner);
    pick(cx, owner, "everyone");
    until(cx, || count(&log, "receive --json") == 1);
    open_pane(cx, reader);
    wait_for(cx, reader, |air| air.on() && !air.queries.reading);
    assert_page_and_chooser(cx, reader, true, old.to_str().unwrap());

    confirm_folder(cx, owner, &new);
    until(cx, || count(&log, "receive --json") == 2);
    assert_page_and_chooser(cx, reader, true, old.to_str().unwrap());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_page_and_chooser(cx, reader, true, new.to_str().unwrap());
    assert_reconciled(cx, reader, new.to_str().unwrap(), true);
    assert_eq!(count(&log, "status --json"), 3);
    pick(cx, owner, "off");
    wait_for_release(cx, owner, reader);
    tick_watch(cx);
    assert_reconciled(cx, reader, new.to_str().unwrap(), false);
    clean_fixture(root);
}

fn tick_watch(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn wait_for_radio_exit(cx: &mut TestAppContext, root: &std::path::Path) {
    until(cx, || {
        root.join("radio-exiting").exists()
            && fs::read_to_string(root.join("machine/airdrop.state"))
                .is_ok_and(|body| body.lines().nth(1) == Some("stopping"))
    });
}

fn wait_for_release(
    cx: &mut TestAppContext,
    owner: WindowHandle<Shell>,
    reader: WindowHandle<Shell>,
) {
    wait_for(cx, owner, |air| !air.transitioning() && !air.on());
    wait_for(cx, reader, |air| !air.shared.probe().seen().has_owner());
}

fn cached_folder(cx: &mut TestAppContext, reader: WindowHandle<Shell>) -> Option<String> {
    reader
        .update(cx, |shell, _, _| {
            shell
                .menu
                .providers
                .airdrop
                .queries
                .configured_dir()
                .map(str::to_owned)
        })
        .unwrap()
}

fn assert_reconciled(
    cx: &mut TestAppContext,
    reader: WindowHandle<Shell>,
    folder: &str,
    receiving: bool,
) {
    wait_for(cx, reader, |air| {
        !air.queries.reading
            && air.queries.configured_dir() == Some(folder)
            && air.on() == receiving
    });
    assert_page_and_chooser(cx, reader, receiving, folder);
}

fn assert_next_receive(
    cx: &mut TestAppContext,
    reader: WindowHandle<Shell>,
    root: &std::path::Path,
    folder: &str,
) {
    let log = root.join("argv.log");
    pick(cx, reader, "everyone");
    until(cx, || {
        count(&log, "receive --json") == 3 && count(&log, "config set") == 3
    });
    let argv = fs::read_to_string(log).unwrap();
    assert_eq!(
        argv.lines().rfind(|line| line.starts_with("config set")),
        Some("config set --audience everyone --json")
    );
    let expected = format!("receive --json --dir {folder} --audience everyone");
    assert_eq!(
        argv.lines()
            .rfind(|line| line.starts_with("receive --json")),
        Some(expected.as_str())
    );
    assert_eq!(
        fs::read_to_string(root.join("folder")).unwrap().trim(),
        folder
    );
}

#[path = "airdrop_watch_folder_tests.rs"]
mod watch_folder;
