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

fn assert_split_read_revalidated(cx: &mut TestAppContext, order: SampleOrder, tag: &str) {
    let (root, windows) = fixture(cx, tag);
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let state = root.join("machine/airdrop.state");
    let saved = root.join("folder");
    let old = root.join("old");
    let new = root.join("new");
    let folder = new.to_str().unwrap();
    open_pane(cx, owner);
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

    fs::remove_file(root.join("hold-fresh-status")).unwrap();
    wait_for(cx, reader, |air| {
        !air.queries.reading && air.queries.configured_dir() == Some(folder)
    });
    assert_eq!(count(&log, "status --json"), 3);
    pick(cx, owner, "off");
    wait_for(cx, owner, |air| !air.transitioning());
    wait_for(cx, reader, |air| !air.shared.probe().seen().has_owner());
    cx.executor().advance_clock(Duration::from_secs(1));
    wait_for(cx, reader, |air| !air.on());
    assert_page_and_chooser(cx, reader, false, folder);
    assert_eq!(count(&log, "status --json"), 3);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_reader_revalidates_a_folder_sampled_before_restart(cx: &mut TestAppContext) {
    assert_split_read_revalidated(cx, SampleOrder::SavedFirst, "reader-saved-before-restart");
}

#[gpui::test]
fn plugin_settings_reader_revalidates_config_after_a_stale_live_sample(cx: &mut TestAppContext) {
    assert_split_read_revalidated(cx, SampleOrder::LiveFirst, "reader-live-before-restart");
}

#[gpui::test]
fn plugin_settings_reader_refreshes_a_folder_change_between_ticks(cx: &mut TestAppContext) {
    let (root, windows) = fixture(cx, "reader-folder-between-ticks");
    let (owner, reader) = (windows[0].0, windows[1].0);
    let log = root.join("argv.log");
    let old = root.join("old");
    let new = root.join("new");
    open_pane(cx, owner);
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
    assert_eq!(count(&log, "status --json"), 2);
    pick(cx, owner, "off");
    wait_for(cx, owner, |air| !air.transitioning());
    clean_fixture(root);
}
