use super::*;
use crate::navigation::history::Entry;
use gpui::AppContext;
use std::{
    os::unix::fs::symlink,
    sync::mpsc::{self, Receiver, Sender},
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
    result: io::Result<Identity>,
) -> Sender<()> {
    let (running, release) = enqueue_blocked(shell, cx, result);
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    release
}

fn enqueue_blocked(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    result: io::Result<Identity>,
) -> (Receiver<()>, Sender<()>) {
    let (started, running) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    shell.update_in(cx, |shell, window, cx| {
        shell.check_user_goto(
            "/stale".into(),
            None,
            (
                move |_: &Path| {
                    let _ = started.send(());
                    let _ = wait.recv();
                    result
                },
                directory_identity,
            ),
            window,
            cx,
        );
    });
    (running, release)
}

fn drain_worker(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    await_keys(|| {
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            shell
                .user_keys
                .goto
                .workers
                .iter()
                .all(|worker| !worker.busy.load(Ordering::Acquire))
        })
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
    let (shell, mut cx, _requests) = mount(cx, file);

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
        navigate(&shell, &mut cx, Step::Open(current.clone()), &current);
        navigate(&shell, &mut cx, Step::Open("/forward".into()), "/forward");
        navigate(&shell, &mut cx, Step::Back, &current);
        let before = listing(&shell, &mut cx);
        assert!(!before.1.is_empty());
        assert_eq!(before.2.len(), 1);
        assert_eq!(before.2[0].path, "/forward");

        shell.update_in(&mut cx, |shell, window, cx| {
            shell.check_user_goto(
                target,
                Some(OsStr::new(alias)),
                (check_destination, directory_identity),
                window,
                cx,
            );
        });
        wait_for_goto(&shell, &mut cx);
        assert_eq!(listing(&shell, &mut cx), before, "{current}");
        assert_eq!(
            places(&shell, &mut cx)[0].as_deref(),
            Some(current.as_str())
        );
    }
    cleanup(&root);
}

#[gpui::test]
fn alias_goto_during_refresh_preserves_history_in_both_reply_orders(cx: &mut TestAppContext) {
    let root = scratch();
    let real = root.join("real");
    std::fs::create_dir(&real).unwrap();
    symlink("real", root.join("alias")).unwrap();
    let real = real.to_str().unwrap();
    let alias = root.join("alias");
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));
    navigate(&shell, &mut cx, Step::Open(real.into()), real);
    navigate(&shell, &mut cx, Step::Open("/forward".into()), "/forward");
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(shell.step(0, Step::Back, window, cx), Ok(true));
    });
    let identity = directory_identity(Path::new(real)).unwrap();
    land_with_identity(&shell, &mut cx, real, identity);
    let before = listing(&shell, &mut cx);
    assert!(!before.1.is_empty());
    assert_eq!(before.2[0].path, "/forward");

    for (index, refresh_first) in [false, true].into_iter().enumerate() {
        let (release, wait) = mpsc::channel();
        let (release_identity, wait_identity) = mpsc::channel::<()>();
        let (probing, probe_started) = mpsc::channel();
        shell.update_in(&mut cx, |shell, window, cx| {
            assert_eq!(shell.step(0, Step::Refresh(None), window, cx), Ok(true));
            assert!(shell.panes[0].as_ref().unwrap().pane.busy());
            shell.check_user_goto(
                alias.to_str().unwrap().into(),
                None,
                (
                    move |target: &Path| {
                        let _ = wait.recv();
                        check_destination(target)
                    },
                    move |_: &Path| {
                        probing.send(()).unwrap();
                        let _ = wait_identity.recv();
                        Ok(identity)
                    },
                ),
                window,
                cx,
            );
        });
        let expected = (before.0 + index + 1, before.1.clone(), before.2.clone());
        if refresh_first {
            land_with_identity(&shell, &mut cx, real, identity);
        }
        shell.read_with(&cx, |shell, _| {
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.busy(), !refresh_first);
        });
        release.send(()).unwrap();
        await_keys(|| {
            cx.run_until_parked();
            probe_started.try_recv() != Err(mpsc::TryRecvError::Empty)
        });
        cx.run_until_parked();
        cx.advance_clock(HERE_TIMEOUT);
        wait_for_goto(&shell, &mut cx);
        drop(release_identity);
        drain_worker(&shell, &mut cx);
        assert_eq!(listing(&shell, &mut cx), expected);
        if !refresh_first {
            shell.read_with(&cx, |shell, _| {
                assert!(shell.panes[0].as_ref().unwrap().pane.busy());
            });
            land_with_identity(&shell, &mut cx, real, identity);
        }
        shell.read_with(&cx, |shell, _| {
            assert!(!shell.panes[0].as_ref().unwrap().pane.busy())
        });
        assert_eq!(listing(&shell, &mut cx), expected);
        assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some(real));
    }
    cleanup(&root);
}

#[gpui::test]
fn goto_discards_a_check_after_navigation_or_a_newer_shortcut(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (shell, mut cx, _requests) = mount(cx, file);
    let release = suspend(&shell, &mut cx, Ok((0, 0)));
    navigate(&shell, &mut cx, Step::Open("/newer".into()), "/newer");
    release.send(()).unwrap();
    wait_for_goto(&shell, &mut cx);
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/newer"));

    let release = suspend(&shell, &mut cx, Ok((0, 0)));
    press(&mut cx, "ctrl-shift-y");
    release.send(()).unwrap();
    wait_for_goto(&shell, &mut cx);
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some(target));
    cleanup(&root);
}

#[gpui::test]
fn goto_stays_silent_when_trash_opens_or_reopens(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));
    navigate(&shell, &mut cx, Step::Open("/first".into()), "/first");
    navigate(&shell, &mut cx, Step::Back, "/files");
    for (result, reopen) in [
        (Ok((0, 0)), false),
        (Err(io::ErrorKind::NotFound.into()), false),
        (Ok((0, 0)), true),
        (Err(io::ErrorKind::NotFound.into()), true),
    ] {
        let release = suspend(&shell, &mut cx, result);
        let before = listing(&shell, &mut cx);
        shell.update_in(&mut cx, |shell, window, cx| {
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
        drain_worker(&shell, &mut cx);
        assert_eq!(listing(&shell, &mut cx), before);
        shell.update_in(&mut cx, |shell, window, cx| {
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
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));
    navigate(&shell, &mut cx, Step::Open("/tab".into()), "/tab");
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.open_tab(0, "/tab".into(), window, cx)
    });
    if shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.busy()) {
        land(&shell, &mut cx, 0, "/tab");
    }
    let release = suspend(&shell, &mut cx, Ok((0, 0)));
    let before = listing(&shell, &mut cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        let old = shell.active_tab_identity(0).unwrap();
        assert!(shell.tab_action("tabNext", window, cx));
        assert_ne!(shell.active_tab_identity(0), Some(old));
    });
    assert_eq!(
        listing(&shell, &mut cx).0,
        before.0,
        "tab switch reused its listing"
    );
    let switched = listing(&shell, &mut cx);
    release.send(()).unwrap();
    drain_worker(&shell, &mut cx);
    assert_eq!(listing(&shell, &mut cx), switched);
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/tab"));
    cleanup(&root);
}

#[gpui::test]
fn goto_root_replaces_the_recent_listing(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(&file, binding("ctrlshift", "Y", "/")).unwrap();
    let (shell, mut cx, _requests) = mount(cx, file);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.recent_open(0, vec![], window, cx)
    });
    land(&shell, &mut cx, 0, "/");
    let before = listing(&shell, &mut cx).0;
    assert!(shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().recent.on));

    press(&mut cx, "ctrl-shift-y");
    wait_for_goto(&shell, &mut cx);
    assert_eq!(listing(&shell, &mut cx).0, before + 1);
    land(&shell, &mut cx, 0, "/");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.recent.on);
        assert!(host.nav.is_folder(&host.pane));
    });
    cleanup(&root);
}

#[gpui::test]
fn goto_stays_silent_when_settings_keymap_or_empty_search_opens(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));

    for chord in ["ctrl-,", "?", "ctrl-f"] {
        for reopen in [false, true] {
            for result in [Ok((0, 0)), Err(io::ErrorKind::NotFound.into())] {
                let release = suspend(&shell, &mut cx, result);
                let generation = shell.read_with(&cx, |shell, _| {
                    shell.panes[0]
                        .as_ref()
                        .unwrap()
                        .pane
                        .swap
                        .session
                        .generation()
                });
                let open = |shell: &Shell| match chord {
                    "ctrl-," => shell.settings.opened,
                    "?" => shell.settings.sheet.is_some(),
                    _ => shell.panes[0].as_ref().unwrap().search.owner.active(),
                };
                press(&mut cx, chord);
                shell.read_with(&cx, |shell, _| {
                    assert!(open(shell), "{chord}");
                    assert!(shell.user_keys.goto.delivery.is_none());
                });
                if reopen {
                    press(&mut cx, "escape");
                    shell.read_with(&cx, |shell, _| assert!(!open(shell), "{chord}"));
                    press(&mut cx, chord);
                }
                let covered = listing(&shell, &mut cx);
                release.send(()).unwrap();
                drain_worker(&shell, &mut cx);
                assert_eq!(listing(&shell, &mut cx), covered);
                shell.update(&mut cx, |shell, cx| {
                    assert!(open(shell), "{chord}");
                    if chord == "ctrl-f" {
                        let host = shell.panes[0].as_ref().unwrap();
                        assert_eq!(host.pane.swap.session.generation(), generation);
                    }
                    shell.status_messages(cx, |messages, _| assert!(messages.errors().is_empty()));
                });
                press(&mut cx, "escape");
                shell.read_with(&cx, |shell, _| assert!(!open(shell), "{chord}"));
            }
        }
    }
    cleanup(&root);
}

#[path = "user_key_goto_worker_tests.rs"]
mod workers;

#[path = "user_key_goto_surface_tests.rs"]
mod surfaces;
