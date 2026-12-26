use super::test_seams::{
    answered, set_answering, ClockGuard, HoldGuard, MultiHoldGuard, ProbeDelayGuard, ProbeHoldGuard,
};
use super::*;
use crate::backend::menu_actions::MenuActions;
use crate::backend::opsreq::OpMsg;
use crate::backend::testdir::TestDir;
use crate::json::{field_bool, field_str, field_usize};
use std::sync::mpsc::Receiver;

const WAIT: Duration = Duration::from_secs(5);

fn remote_body(mount: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs s:/r rw\n",
        mount.display()
    )
}

fn recv_id(rx: &Receiver<OpMsg>, want: usize) -> String {
    let end = Instant::now() + WAIT;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "timed out waiting for menu reply id={want}"
        );
        let line = match rx.recv_timeout(left).expect("menu reply") {
            OpMsg::Meta { line } | OpMsg::MenuDeleteDone { line } => line,
            _ => continue,
        };
        if field_usize(&line, "id") == Some(want) {
            return line;
        }
    }
}

#[test]
fn progress_extends_silence_limit_past_call_deadline() {
    let remote = TestDir::new("menu-rem-progress");
    let f0 = remote.file("f0.txt", "0");
    let f1 = remote.file("f1.txt", "1");
    let f2 = remote.file("f2.txt", "2");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let clock = ClockGuard::install(remote.path().to_path_buf());
    let (_h0, _, s0, r0) = HoldGuard::install(f0.clone(), None);
    let (_h1, _, s1, r1) = HoldGuard::install(f1.clone(), None);
    let (_h2, _, s2, r2) = HoldGuard::install(f2.clone(), None);
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    let paths = [f0, f1, f2]
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert!(menu.request(
        r#"{"c":"menuaction","op":"snapshot","id":1}"#.into(),
        paths,
        None,
    ));

    // Each file takes 4,000 ms (< 5,000 ms CALL_DEADLINE), totalling 12,000 ms (> 2x CALL_DEADLINE).
    s0.recv_timeout(WAIT).expect("f0 entered");
    clock.set_ms(4_000);
    let _ = r0.send(());
    clock.wait_observed(1, WAIT);

    s1.recv_timeout(WAIT).expect("f1 entered");
    clock.set_ms(8_000);
    let _ = r1.send(());
    clock.wait_observed(2, WAIT);

    s2.recv_timeout(WAIT).expect("f2 entered");
    clock.set_ms(12_000);
    let _ = r2.send(());

    let reply = recv_id(&rx, 1);
    assert!(
        field_bool(&reply, "ok"),
        "healthy slow menu failed: {reply}"
    );
    assert_eq!(field_usize(&reply, "count"), Some(3));
    assert!(!iomount::is_stuck(remote.path(), iomount::STUCK_TTL));
}

#[test]
fn silence_after_progress_times_out_and_stops_remaining_items() {
    let remote = TestDir::new("menu-rem-silent-mid");
    let f0 = remote.file("f0.txt", "0");
    let f1 = remote.file("f1.txt", "1");
    let f2 = remote.file("f2.txt", "2");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let clock = ClockGuard::install(remote.path().to_path_buf());
    let (_h0, _, s0, r0) = HoldGuard::install(f0.clone(), None);
    let (_h1, _, s1, r1) = HoldGuard::install(f1.clone(), None);
    let (_h2, hits2, _, _r2) = HoldGuard::install(f2.clone(), None);
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    let paths = [f0, f1, f2]
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert!(menu.request(
        r#"{"c":"menuaction","op":"snapshot","id":1}"#.into(),
        paths,
        None,
    ));

    // f0 answers at 4,000 ms, resetting the silence clock to 4,000 ms.
    s0.recv_timeout(WAIT).expect("f0 entered");
    clock.set_ms(4_000);
    let _ = r0.send(());
    clock.wait_observed(1, WAIT);

    // f1 hangs: at 8,999 ms (4,999 ms silent) it must still wait; at 9,000 ms (5,000 ms silent) it times out.
    s1.recv_timeout(WAIT).expect("f1 entered");
    clock.set_ms(8_999);
    assert!(rx.recv_timeout(Duration::from_millis(60)).is_err());
    clock.set_ms(9_000);

    let reply = recv_id(&rx, 1);
    assert!(!field_bool(&reply, "ok"), "{reply}");
    assert!(
        field_str(&reply, "error")
            .unwrap_or_default()
            .contains("is not responding"),
        "{reply}"
    );
    assert!(iomount::is_stuck(remote.path(), iomount::STUCK_TTL));

    // When f1 eventually unblocks, the worker sees cancellation and never inspects f2.
    let _ = r1.send(());
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(hits2.load(Ordering::SeqCst), 0);
}

#[test]
fn one_long_step_on_a_server_that_still_answers_is_not_silence() {
    let remote = TestDir::new("menu-rem-long-step");
    let big = remote.file("big.txt", "0");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let clock = ClockGuard::install(remote.path().to_path_buf());
    set_answering(remote.path());
    let (_hold, _, started, release) = HoldGuard::install(big.clone(), None);
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);
    let line = r#"{"c":"menuaction","op":"snapshot","id":1}"#;
    assert!(menu.request(line.into(), vec![big.to_string_lossy().into()], None));
    started.recv_timeout(WAIT).expect("the step began");

    // Six times half the limit, so three limits pass inside one step.
    for step in 1..=6u64 {
        clock.set_ms(step * 2_500);
        let end = Instant::now() + WAIT;
        while answered(remote.path()) < step as usize {
            assert!(Instant::now() < end, "no answer counted at step {step}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let _ = release.send(());
    let reply = recv_id(&rx, 1);
    assert!(field_bool(&reply, "ok"), "{reply}");
    assert!(!iomount::is_stuck(remote.path(), iomount::STUCK_TTL));
}

#[test]
fn the_silent_mount_is_named_and_not_the_one_that_answers() {
    let (alive, dead) = (
        TestDir::new("menu-rem-alive"),
        TestDir::new("menu-rem-dead"),
    );
    set_answering(alive.path());
    let mounts = [alive.path().to_path_buf(), dead.path().to_path_buf()];
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (cancel, wake) = (Cancellation::default(), CancelWake::default());
    let limit = Duration::from_secs(1);
    let outcome = run(
        &mounts,
        limit,
        &cancel,
        &wake,
        || {},
        move |_| held.recv().is_ok(),
    );
    assert!(matches!(&outcome, Outcome::TimedOut(mount) if *mount == mounts[1]));
    assert!(!iomount::is_stuck(&mounts[0], iomount::STUCK_TTL));
    let _ = release.send(());
    iomount::clear_stuck(&mounts[1]);
}

fn wait_until(desc: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !cond() {
        assert!(Instant::now() < end, "timed out waiting for {desc}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn repeated_open_cancel_on_stuck_mount_bounds_workers_and_probes_while_local_answers() {
    let dead = TestDir::new("menu-rem-cap-dead");
    let healthy = TestDir::new("menu-rem-cap-ok");
    let local = TestDir::new("menu-rem-cap-local");
    let dfile = dead.file("d.txt", "dead");
    let hfile = healthy.file("h.txt", "healthy");
    let lfile = local.file("l.txt", "local");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs s:/d rw\n31 1 0:46 / {} rw - fuse.sshfs s:/h rw\n",
        dead.path().display(),
        healthy.path().display(),
    );
    let _body = iomount::test_hold_body(body);
    let clock = ClockGuard::install(dead.path().to_path_buf());
    let hold_workers = MultiHoldGuard::install(dfile.clone(), Some(dead.path().to_path_buf()));
    let hold_probe = ProbeHoldGuard::install(dead.path().to_path_buf());
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    // Fill the per-mount worker cap (2) and probe cap (1) via repeated open + cancel before 5 s.
    for round in 1..=limits::MAX_WORKERS_PER_MOUNT {
        let req = format!(r#"{{"c":"menuaction","op":"snapshot","id":{round}}}"#);
        assert!(menu.request(req, vec![dfile.to_string_lossy().into()], None));
        hold_workers.wait_entries(round, WAIT);
        clock.set_ms(round as u64 * 2_500);
        hold_probe.wait_spawns(1, WAIT);
        let local_id = 100 + round;
        let local_req = format!(r#"{{"c":"menuaction","op":"snapshot","id":{local_id}}}"#);
        assert!(menu.request(local_req, vec![lfile.to_string_lossy().into()], None));
        assert!(
            field_bool(&recv_id(&rx, local_id), "ok"),
            "local menu must answer immediately"
        );
    }

    // Further requests on the stuck mount are rejected immediately with zero extra threads.
    for extra in 10..15usize {
        let req = format!(r#"{{"c":"menuaction","op":"snapshot","id":{extra}}}"#);
        assert!(menu.request(req, vec![dfile.to_string_lossy().into()], None));
        let reply = recv_id(&rx, extra);
        assert!(
            !field_bool(&reply, "ok"),
            "capped mount must reject immediately: {reply}"
        );
        assert!(
            field_str(&reply, "error")
                .unwrap_or_default()
                .contains("is not responding"),
            "{reply}"
        );
    }
    assert_eq!(hold_workers.entries(), limits::MAX_WORKERS_PER_MOUNT);
    assert_eq!(hold_probe.spawns(), limits::MAX_PROBES_PER_MOUNT);
    assert_eq!(
        limits::active_counts(dead.path()),
        (limits::MAX_WORKERS_PER_MOUNT, limits::MAX_PROBES_PER_MOUNT)
    );

    // Local menus and other healthy remote mounts stay completely unaffected.
    assert!(menu.request(
        r#"{"c":"menuaction","op":"snapshot","id":200}"#.into(),
        vec![hfile.to_string_lossy().into()],
        None,
    ));
    assert!(
        field_bool(&recv_id(&rx, 200), "ok"),
        "healthy mount must still answer"
    );

    // Dropping the holds lets threads exit, RAII permits clean up, and the mount recovers.
    hold_workers.release();
    hold_probe.release();
    wait_until("worker and probe permits released", || {
        limits::active_counts(dead.path()) == (0, 0)
    });
    assert!(menu.request(
        r#"{"c":"menuaction","op":"snapshot","id":201}"#.into(),
        vec![dfile.to_string_lossy().into()],
        None,
    ));
    assert!(
        field_bool(&recv_id(&rx, 201), "ok"),
        "mount must recover after permits drop"
    );
}

#[test]
fn delayed_two_mount_probes_succeed_when_healthy_and_only_mark_silent_mount_stuck() {
    // (a) Two healthy mounts each taking 2 s to answer statfs must both succeed past 5 s.
    let (a, b) = (TestDir::new("menu-rem-2m-a"), TestDir::new("menu-rem-2m-b"));
    let mounts = [a.path().to_path_buf(), b.path().to_path_buf()];
    let clock = ClockGuard::install(mounts[0].clone());
    let probe_a = ProbeDelayGuard::install(mounts[0].clone(), &clock, 2_000);
    let probe_b = ProbeDelayGuard::install(mounts[1].clone(), &clock, 2_000);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let mounts_bg = mounts.clone();
    std::thread::spawn(move || {
        let (cancel, wake) = (Cancellation::default(), CancelWake::default());
        let outcome = run(
            &mounts_bg,
            Duration::from_secs(5),
            &cancel,
            &wake,
            || {},
            move |_| {
                let _ = entered_tx.send(());
                release_rx.recv().is_ok()
            },
        );
        let _ = out_tx.send(outcome);
    });
    entered_rx.recv_timeout(WAIT).expect("worker entered");

    clock.set_ms(2_500);
    wait_until("both probes started in parallel", || {
        probe_a.spawns() == 1 && probe_b.spawns() == 1
    });
    clock.set_ms(4_500);
    wait_until("both healthy mounts answered", || {
        answered(&mounts[0]) >= 1 && answered(&mounts[1]) >= 1
    });
    clock.set_ms(5_500);
    assert!(
        out_rx.recv_timeout(Duration::from_millis(60)).is_err(),
        "two healthy 2 s mounts must not falsely time out at 5 s"
    );
    let _ = release_tx.send(());
    let outcome = out_rx
        .recv_timeout(WAIT)
        .expect("healthy two-mount run completed");
    assert!(matches!(outcome, Outcome::Done(true)));
    assert!(!iomount::is_stuck(&mounts[0], iomount::STUCK_TTL));
    assert!(!iomount::is_stuck(&mounts[1], iomount::STUCK_TTL));
    drop((probe_a, probe_b, clock));

    // (b) One healthy 2 s mount + one silent mount in both orders marks ONLY the silent mount stuck.
    for reverse in [false, true] {
        let (ok_dir, bad_dir) = (
            TestDir::new(&format!("menu-rem-mix-ok-{reverse}")),
            TestDir::new(&format!("menu-rem-mix-bad-{reverse}")),
        );
        let ok_mount = ok_dir.path().to_path_buf();
        let bad_mount = bad_dir.path().to_path_buf();
        let pair = if reverse {
            [bad_mount.clone(), ok_mount.clone()]
        } else {
            [ok_mount.clone(), bad_mount.clone()]
        };
        let clock = ClockGuard::install(pair[0].clone());
        let probe_ok = ProbeDelayGuard::install(ok_mount.clone(), &clock, 2_000);
        let (ent_tx, ent_rx) = std::sync::mpsc::channel::<()>();
        let (rel_tx, rel_rx) = std::sync::mpsc::channel::<()>();
        let (res_tx, res_rx) = std::sync::mpsc::channel();
        let pair_bg = pair.clone();
        std::thread::spawn(move || {
            let (cancel, wake) = (Cancellation::default(), CancelWake::default());
            let out = run(
                &pair_bg,
                Duration::from_secs(5),
                &cancel,
                &wake,
                || {},
                move |_| {
                    let _ = ent_tx.send(());
                    rel_rx.recv().is_ok()
                },
            );
            let _ = res_tx.send(out);
        });
        ent_rx.recv_timeout(WAIT).expect("mix worker entered");
        clock.set_ms(2_500);
        wait_until("healthy mount probe started", || probe_ok.spawns() == 1);
        clock.set_ms(4_500);
        wait_until("healthy mount answered", || answered(&ok_mount) >= 1);
        clock.set_ms(5_000);
        let out = res_rx.recv_timeout(WAIT).expect("silent mount timed out");
        assert!(
            matches!(&out, Outcome::TimedOut(m) if *m == bad_mount),
            "only silent mount should time out (reverse={reverse})"
        );
        assert!(iomount::is_stuck(&bad_mount, iomount::STUCK_TTL));
        assert!(!iomount::is_stuck(&ok_mount, iomount::STUCK_TTL));
        let _ = rel_tx.send(());
        wait_until("aborted worker permit released", || {
            limits::active_counts(&ok_mount).0 == 0 && limits::active_counts(&bad_mount).0 == 0
        });
        iomount::clear_stuck(&bad_mount);
    }
}
