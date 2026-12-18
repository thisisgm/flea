use super::*;
use crate::navigation::history::Entry;
use gpui::AppContext;
use std::{
    os::unix::fs::symlink,
    sync::mpsc::{self, Sender},
    time::Duration,
};

fn navigate(shell: &Entity<Shell>, cx: &mut VisualTestContext, step: Step, path: &str) {
    shell.update_in(cx, |shell, window, cx| {
        assert_eq!(shell.step(0, step, window, cx), Ok(true));
    });
    land(shell, cx, 0, path);
}

fn listing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (usize, Vec<Entry>, Vec<Entry>) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (
            host.pane.list_requests,
            host.nav.history.back.clone(),
            host.nav.history.forward.clone(),
        )
    })
}

fn suspend(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    result: io::Result<bool>,
) -> Sender<()> {
    let (started, running) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    shell.update_in(cx, |shell, window, cx| {
        shell.check_user_goto(
            "/stale".into(),
            None,
            move |_, _| {
                let _ = started.send(());
                if wait.recv().is_err() {
                    return Ok(true);
                }
                result
            },
            window,
            cx,
        );
    });
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    release
}

fn drain_worker(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let drained = shell.update(cx, |shell, _| {
        shell.user_keys.goto.submit(|| Ok(true)).unwrap()
    });
    await_keys(|| {
        cx.run_until_parked();
        drained.try_recv().is_ok()
    });
    cx.run_until_parked();
}

#[gpui::test]
fn goto_same_directory_preserves_both_history_stacks_and_listing(cx: &mut TestAppContext) {
    let root = scratch();
    std::fs::create_dir_all(root.join("real/sub")).unwrap();
    symlink("real", root.join("alias")).unwrap();
    let real = root.join("real");
    let real = real.to_str().unwrap();
    let alias = root.join("alias");
    let alias = alias.to_str().unwrap();
    let file = root.join("keys.toml");
    let (shell, cx, _requests) = mount(cx, file);

    for (current, target) in [
        (real.into(), alias.into()),
        (alias.into(), real.into()),
        (real.into(), "~".into()),
        (real.into(), format!("{real}/sub/..")),
        (real.into(), format!("{real}//./sub//../")),
        (real.into(), format!("{real}/")),
        (format!("{real}/"), real.into()),
        (format!("{real}//"), real.into()),
    ] {
        navigate(&shell, cx, Step::Open(current.clone()), &current);
        navigate(&shell, cx, Step::Open("/forward".into()), "/forward");
        navigate(&shell, cx, Step::Back, &current);
        let before = listing(&shell, cx);
        assert!(!before.1.is_empty());
        assert_eq!(before.2.len(), 1);
        assert_eq!(before.2[0].path, "/forward");

        shell.update_in(cx, |shell, window, cx| {
            shell.check_user_goto(
                target,
                Some(OsStr::new(alias)),
                check_destination,
                window,
                cx,
            );
        });
        wait_for_goto(&shell, cx);
        assert_eq!(listing(&shell, cx), before, "{current}");
        assert_eq!(places(&shell, cx)[0].as_deref(), Some(current.as_str()));
    }
    cleanup(&root);
}

#[gpui::test]
fn goto_keeps_one_blocking_check_and_only_the_newest_queued_shortcut(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(
        &file,
        binding("ctrlshift", "Y", target) + &binding("ctrlshift", "U", "/missing"),
    )
    .unwrap();
    let (shell, cx, _requests) = mount(cx, file);
    let release = suspend(&shell, cx, Ok(false));
    let before = listing(&shell, cx);
    for _ in 0..32 {
        press(cx, "ctrl-shift-u");
    }
    press(cx, "ctrl-shift-y");
    let background = cx.background_spawn(async { 42 });
    cx.run_until_parked();
    assert!(background.is_ready());
    assert_eq!(listing(&shell, cx), before);
    shell.update(cx, |shell, cx| {
        assert_eq!(shell.user_keys.goto.worker.as_ref().unwrap().len(), 1);
        shell.status_messages(cx, |messages, _| assert!(messages.errors().is_empty()));
    });

    release.send(()).unwrap();
    wait_for_goto(&shell, cx);
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(target));
    assert_eq!(listing(&shell, cx).0, before.0 + 1);
    shell.update(cx, |shell, cx| {
        shell.status_messages(cx, |messages, _| assert!(messages.errors().is_empty()));
    });
    cleanup(&root);
}

#[gpui::test]
fn goto_discards_a_check_after_navigation_or_a_newer_shortcut(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (shell, cx, _requests) = mount(cx, file);
    let release = suspend(&shell, cx, Ok(false));
    navigate(&shell, cx, Step::Open("/newer".into()), "/newer");
    release.send(()).unwrap();
    wait_for_goto(&shell, cx);
    assert_eq!(places(&shell, cx)[0].as_deref(), Some("/newer"));

    let release = suspend(&shell, cx, Ok(false));
    press(cx, "ctrl-shift-y");
    release.send(()).unwrap();
    wait_for_goto(&shell, cx);
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(target));
    cleanup(&root);
}

#[gpui::test]
fn goto_stays_silent_when_trash_opens_or_reopens(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, cx, _requests) = mount(cx, root.join("keys.toml"));
    navigate(&shell, cx, Step::Open("/first".into()), "/first");
    navigate(&shell, cx, Step::Back, "/files");
    for (result, reopen) in [
        (Ok(false), false),
        (Err(io::ErrorKind::NotFound.into()), false),
        (Ok(false), true),
        (Err(io::ErrorKind::NotFound.into()), true),
    ] {
        let release = suspend(&shell, cx, result);
        let before = listing(&shell, cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.mount_trash(window, cx);
            let trash = shell.trash.as_ref().unwrap();
            trash.pane.update(cx, |pane, _| pane.monitor_start = None);
            assert!(shell.trash_action("openTrash", window, cx));
            assert!(shell.trash_opened(cx));
            assert!(shell.user_keys.goto.delivery.is_none());
            if reopen {
                shell.drop_trash(0, window, cx);
                assert!(!shell.trash_opened(cx));
                assert!(shell.trash_action("openTrash", window, cx));
            }
        });
        release.send(()).unwrap();
        drain_worker(&shell, cx);
        assert_eq!(listing(&shell, cx), before);
        shell.update_in(cx, |shell, window, cx| {
            assert!(shell.trash_opened(cx));
            shell.status_messages(cx, |messages, _| assert!(messages.errors().is_empty()));
            shell.drop_trash(0, window, cx);
        });
    }
    cleanup(&root);
}

#[gpui::test]
fn goto_does_not_follow_a_tab_switch_that_reuses_the_listing(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, cx, _requests) = mount(cx, root.join("keys.toml"));
    navigate(&shell, cx, Step::Open("/tab".into()), "/tab");
    shell.update_in(cx, |shell, window, cx| {
        shell.open_tab(0, "/tab".into(), window, cx)
    });
    if shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.busy()) {
        land(&shell, cx, 0, "/tab");
    }
    let release = suspend(&shell, cx, Ok(false));
    let before = listing(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        let old = shell.active_tab_identity(0).unwrap();
        assert!(shell.tab_action("tabNext", window, cx));
        assert_ne!(shell.active_tab_identity(0), Some(old));
    });
    assert_eq!(
        listing(&shell, cx).0,
        before.0,
        "tab switch reused its listing"
    );
    let switched = listing(&shell, cx);
    release.send(()).unwrap();
    drain_worker(&shell, cx);
    assert_eq!(listing(&shell, cx), switched);
    assert_eq!(places(&shell, cx)[0].as_deref(), Some("/tab"));
    cleanup(&root);
}

#[gpui::test]
fn goto_root_replaces_the_recent_listing(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(&file, binding("ctrlshift", "Y", "/")).unwrap();
    let (shell, cx, _requests) = mount(cx, file);
    shell.update_in(cx, |shell, window, cx| {
        shell.recent_open(0, vec![], window, cx)
    });
    land(&shell, cx, 0, "/");
    let before = listing(&shell, cx).0;
    assert!(shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().recent.on));

    press(cx, "ctrl-shift-y");
    wait_for_goto(&shell, cx);
    assert_eq!(listing(&shell, cx).0, before + 1);
    land(&shell, cx, 0, "/");
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.recent.on);
        assert!(host.nav.is_folder(&host.pane));
    });
    cleanup(&root);
}
