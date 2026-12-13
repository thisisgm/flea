use super::*;

const QUIT_TEST_LIMIT: Duration = Duration::from_secs(1);

#[test]
fn quitting_reaps_a_finished_stock_send_and_reports_its_exit_status() {
    let fixture = crate::backend::testdir::TestDir::new("taildrop-quit");
    for (code, label, expected) in [
        (0, "Alpha", "Sent to Alpha\n"),
        (7, "Alpha", "Could not send to Alpha (exit status: 7)\n"),
        (
            0,
            "Alpha\x1b]52;c;dGVzdA==\x07\u{202e}Host",
            "Sent to Alpha]52;c;dGVzdA==Host\n",
        ),
    ] {
        let stock = fixture.script(taildrop_send::STOCK, &format!("#!/bin/sh\nexit {code}\n"));
        let mut model = sender_model(&stock);
        model.taildrop.sending = Some(label.into());
        let proc = child_proc(&model.taildrop);
        let pid = model.taildrop.child.as_ref().unwrap().id();
        let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
        // SAFETY: waitid writes into info and leaves our exited child waitable.
        let status = unsafe {
            libc::waitid(
                libc::P_PID,
                pid,
                info.as_mut_ptr(),
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        assert_eq!(status, 0);
        assert_eq!(process_state(&proc).as_deref(), Some("Z"));
        let (mut wire, reader) = crate::tui::wire::echo_wire();
        let map = crate::tui::keymap::Map::parse("[[text]]\nchar = \"q\"\naction = \"quit\"");
        let key = crate::tui::input::Key::character('q', "");
        crate::tui::actions::key(&mut model, &key, &map, &mut wire).unwrap();
        assert!(model.quit);
        assert_eq!(quit_report(model), expected);
        assert!(!proc.exists(), "finished sender was not reaped");
        crate::tui::wire::finish(wire, reader);
    }
}

#[test]
fn quit_leaves_a_stock_sender_running_without_reporting_it() {
    assert_sender_detaches(taildrop_send::STOCK);
}

#[test]
fn quit_leaves_a_non_stock_sender_running_without_reporting_it() {
    assert_sender_detaches(taildrop_send::OMARCHY);
}

fn assert_sender_detaches(sender: &str) {
    let fixture = crate::backend::testdir::TestDir::new("taildrop-detached-quit");
    let launcher = fixture.script(sender, "#!/bin/sh\nexec /usr/bin/sleep infinity\n");
    let model = sender_model(&launcher);
    let proc = child_proc(&model.taildrop);
    let pid = model.taildrop.child.as_ref().unwrap().id() as i32;
    if sender == taildrop_send::STOCK {
        // SAFETY: getpgid reads the process group of our live child.
        assert_eq!(unsafe { libc::getpgid(pid) }, pid);
    }
    let (report, elapsed) = std::thread::scope(|scope| {
        let (done, watchdog) = mpsc::channel::<()>();
        scope.spawn(move || {
            if watchdog.recv_timeout(QUIT_TEST_LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
                let _ = flea::procsignal::signal_process(pid, flea::forkjail::SIGKILL);
            }
        });
        let started = Instant::now();
        let report = quit_report(model);
        let elapsed = started.elapsed();
        drop(done);
        (report, elapsed)
    });
    let still_running = process_state(&proc).is_some_and(|state| state != "Z" && state != "X");
    if still_running {
        let _ = flea::procsignal::signal_process(pid, flea::forkjail::SIGKILL);
    }
    let deadline = Instant::now() + QUIT_TEST_LIMIT;
    while proc.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!proc.exists(), "fixture sender was not reaped");
    assert!(still_running, "{sender} exited before cleanup");
    assert!(elapsed < QUIT_TEST_LIMIT, "quit blocked for {elapsed:?}");
    assert!(report.is_empty(), "unexpected quit report: {report:?}");
}

fn process_state(proc: &std::path::Path) -> Option<String> {
    let stat = std::fs::read_to_string(proc.join("stat")).ok()?;
    let (_, fields) = stat.rsplit_once(") ")?;
    fields.split_whitespace().next().map(str::to_owned)
}
