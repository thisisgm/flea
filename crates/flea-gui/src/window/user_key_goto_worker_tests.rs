use super::*;

#[gpui::test]
fn goto_uses_another_slot_while_a_target_check_is_blocked(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (shell, cx, _requests) = mount(cx, file);
    let release = suspend(&shell, cx, Ok((0, 0)));
    let before = listing(&shell, cx);

    press(cx, "ctrl-shift-y");
    wait_for_goto(&shell, cx);
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(target));
    assert_eq!(listing(&shell, cx).0, before.0 + 1);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.user_keys.goto.workers.len(), 2)
    });

    release.send(()).unwrap();
    drain_worker(&shell, cx);
    cleanup(&root);
}

#[gpui::test]
fn goto_reports_saturation_without_spawning_extra_workers(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (shell, cx, _requests) = mount(cx, file);
    let blocked: Vec<_> = (0..MAX_WORKERS)
        .map(|_| suspend(&shell, cx, Ok((0, 0))))
        .collect();
    let before = listing(&shell, cx);
    for _ in 0..32 {
        let (running, _release) = enqueue_blocked(&shell, cx, Ok((0, 0)));
        assert_eq!(running.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
    press(cx, "ctrl-shift-y");
    let background = cx.background_spawn(async { 42 });
    cx.run_until_parked();
    assert!(background.is_ready());
    assert_eq!(listing(&shell, cx), before);
    shell.update(cx, |shell, cx| {
        assert_eq!(shell.user_keys.goto.workers.len(), MAX_WORKERS);
        assert!(shell.user_keys.goto.delivery.is_none());
        shell.status_messages(cx, |messages, _| {
            let error = &messages.errors().last().unwrap().text;
            assert!(error.contains(target), "{error}");
            assert!(
                error.contains("folder shortcut workers are busy"),
                "{error}"
            );
        });
    });

    for release in blocked {
        release.send(()).unwrap();
    }
    drain_worker(&shell, cx);
    press(cx, "ctrl-shift-y");
    wait_for_goto(&shell, cx);
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(target));
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.user_keys.goto.workers.len(), MAX_WORKERS)
    });
    cleanup(&root);
}

#[gpui::test]
fn goto_leaves_a_folder_whose_identity_check_stalls(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, cx, _requests) = mount(cx, root.join("keys.toml"));
    let here = "/dead-current-mount";
    navigate(&shell, cx, Step::Open(here.into()), here);
    let (started, running) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    shell.update_in(cx, |shell, window, cx| {
        shell.check_user_goto(
            root.to_str().unwrap().into(),
            None,
            (check_destination, move |path: &Path| {
                assert_eq!(path, Path::new(here));
                started.send(()).unwrap();
                let _ = wait.recv();
                Err(io::ErrorKind::TimedOut.into())
            }),
            window,
            cx,
        );
    });
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    cx.run_until_parked();
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(here));
    cx.executor().advance_clock(HERE_TIMEOUT);
    wait_for_goto(&shell, cx);
    assert_eq!(places(&shell, cx)[0].as_deref(), root.to_str());
    assert_eq!(listing(&shell, cx).1.last().unwrap().path, here);

    release.send(()).unwrap();
    drain_worker(&shell, cx);
    cleanup(&root);
}
