// Tests for adaptive gio chunking, probe silence bounds, and retry timestamp preservation.
use super::*;

const T0: &str = "2026-10-11T12:00:00";
const T1: &str = "2026-10-11T12:00:10";
const T2: &str = "2026-10-11T12:00:20";

// The one item every scripted probe names, so a scripted Present is always the source the first call was given.
fn present() -> Look {
    Look::Present(ItemIdentity::from_parts(
        1,
        2,
        0o100000,
        3,
        (4, 0),
        (5, 0),
        None,
    ))
}

#[test]
fn a_slow_server_is_read_to_the_end_and_a_silent_one_keeps_what_answered() {
    let silence = Duration::from_millis(900);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(300));
            let _ = tx.send(present());
        }
    });
    assert_eq!(gather(&rx, 4, silence), vec![present(); 4]);

    let (tx, rx) = mpsc::channel();
    tx.send(Look::Gone).unwrap();
    let states = gather(&rx, 3, Duration::from_millis(50));
    assert_eq!(states, [Look::Gone, Look::Unknown, Look::Unknown]);
    drop(tx);
}

fn out(code: i32, stdout: &str) -> std::process::Output {
    std::process::Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
    }
}

#[test]
fn unknown_gone_before_retry_keeps_first_stamp_without_resending_gio() {
    let (p0, p1) = (
        PathBuf::from("/tmp/flea-recheck-0"),
        PathBuf::from("/tmp/flea-recheck-1"),
    );
    let (mut calls, mut probes) = (
        0usize,
        vec![
            vec![present(), present()],
            vec![Look::Gone, Look::Unknown],
            vec![Look::Gone],
        ]
        .into_iter(),
    );
    let mut clock = vec!["2026-10-11T12:00:00", "2026-10-11T12:00:10"].into_iter();
    let batch = run_with(
        &[&p0, &p1],
        &[0, 1],
        false,
        |_| {
            calls += 1;
            Some(out(124, ""))
        },
        |_, _| probes.next().unwrap(),
        || clock.next().unwrap().into(),
    );
    assert_eq!(
        calls, 1,
        "re-check caught the moved item before retrying gio"
    );
    assert_eq!(batch.states, [PathState::Gone, PathState::Gone]);
    assert_eq!(batch.stamps, ["2026-10-11T12:00:00", "2026-10-11T12:00:00"]);
}

#[test]
fn retried_unknown_item_preserves_first_stamp_so_undo_restores_it() {
    let d = crate::backend::testdir::TestDir::new("trash-gio-unknown-stamp");
    let (can, f0, f1, f2) = (
        d.dir("can"),
        d.file("f0.txt", "0"),
        d.file("f1.txt", "moved-early"),
        d.file("f2.txt", "2"),
    );
    let kept = can.join("f1.txt");
    std::fs::rename(&f1, &kept).unwrap();
    let mut calls = 0usize;
    let mut probes = vec![
        vec![present(), present(), present()],
        vec![Look::Gone, Look::Unknown, present()],
        vec![Look::Unknown],
        vec![Look::Gone],
        vec![present()],
        vec![Look::Gone],
    ]
    .into_iter();
    let mut clock = vec![
        "2026-10-11T12:00:00",
        "2026-10-11T12:00:10",
        "2026-10-11T12:00:20",
    ]
    .into_iter();
    let batch = run_with(
        &[&f0, &f1, &f2],
        &[0, 1, 2],
        false,
        |_| {
            calls += 1;
            Some(out(
                match calls {
                    1 => 124,
                    2 => 1,
                    _ => 0,
                },
                "",
            ))
        },
        |_, _| probes.next().unwrap(),
        || clock.next().unwrap().into(),
    );
    assert_eq!((calls, &batch.states[..]), (3, &[PathState::Gone; 3][..]));
    assert_eq!(
        batch.stamps,
        [
            "2026-10-11T12:00:00",
            "2026-10-11T12:00:00",
            "2026-10-11T12:00:20"
        ]
    );
    let (f1_g, kept_g) = (f1.clone(), kept.clone());
    let _stand =
        super::super::tests::StandIn::hold(std::rc::Rc::new(move |args: &[&str]| match args {
            ["trash", "--list"] => Some(out(0, &format!("trash:///f1.txt\t{}\n", f1_g.display()))),
            ["info", _, "trash:///f1.txt"] => Some(out(
                0,
                "attributes:\n  trash::deletion-date: 2026-10-11T12:00:01\n",
            )),
            ["trash", "--restore", "trash:///f1.txt"] => {
                std::fs::rename(&kept_g, &f1_g).unwrap();
                Some(out(0, ""))
            }
            _ => Some(out(1, "")),
        }));
    assert!(
        super::super::restore(&Entry::unresolved(
            f1.clone(),
            Vec::new(),
            "2026-10-11T12:00:10".into()
        ))
        .is_err(),
        "later retry stamp misses the 5s undo window"
    );
    super::super::restore(&Entry::unresolved(
        f1.clone(),
        Vec::new(),
        batch.stamps[1].clone(),
    ))
    .expect("preserved first-call stamp restores via undo");
    assert_eq!(std::fs::read_to_string(&f1).unwrap(), "moved-early");
}

#[test]
fn rechecked_present_item_clears_stale_unknown_stamp() {
    let (p0, p1) = (
        PathBuf::from("/tmp/flea-present-0"),
        PathBuf::from("/tmp/flea-present-1"),
    );
    let (mut calls, mut probes) = (
        0usize,
        vec![
            vec![present(), present()],
            vec![Look::Gone, Look::Unknown],
            vec![present()],
            vec![Look::Gone],
        ]
        .into_iter(),
    );
    let mut clock = vec!["2026-10-11T12:00:00", "2026-10-11T12:00:25"].into_iter();
    let batch = run_with(
        &[&p0, &p1],
        &[0, 1],
        false,
        |_| {
            calls += 1;
            Some(out(if calls == 1 { 124 } else { 0 }, ""))
        },
        |_, _| probes.next().unwrap(),
        || clock.next().unwrap().into(),
    );
    assert_eq!(
        (calls, &batch.states[..]),
        (2, &[PathState::Gone, PathState::Gone][..])
    );
    assert_eq!(batch.stamps, ["2026-10-11T12:00:00", "2026-10-11T12:00:25"]);
}

#[test]
fn a_retry_never_trashes_a_file_recreated_at_a_moved_path() {
    // The check after the first call either times out on the moved path or already sees the new file there.
    for check_times_out in [true, false] {
        let d = crate::backend::testdir::TestDir::new("trash-gio-replaced");
        let (can, f0, f1) = (
            d.dir("can"),
            d.file("f0.txt", "0"),
            d.file("f1.txt", "selected"),
        );
        let (calls, looks) = (std::cell::Cell::new(0usize), std::cell::Cell::new(0usize));
        let batch = run_with(
            &[&f0, &f1],
            &[0, 1],
            false,
            |args| {
                calls.set(calls.get() + 1);
                for path in &args[2..] {
                    let from = Path::new(path);
                    let kept = format!("{}-{}", calls.get(), from.file_name().unwrap().display());
                    std::fs::rename(from, can.join(kept)).unwrap();
                }
                std::fs::write(&f1, "never selected").unwrap();
                Some(out(if calls.get() == 1 { 124 } else { 0 }, ""))
            },
            |paths, remote| {
                looks.set(looks.get() + 1);
                let mut seen = look_all(paths, remote);
                if check_times_out && looks.get() == 2 {
                    seen[1] = Look::Unknown;
                }
                seen
            },
            || T0.into(),
        );
        assert_eq!(calls.get(), 1, "the replacement was never sent to gio");
        assert_eq!(std::fs::read_to_string(&f1).unwrap(), "never selected");
        assert_eq!(
            std::fs::read_to_string(can.join("1-f1.txt")).unwrap(),
            "selected"
        );
        assert_eq!(batch.states, [PathState::Gone, PathState::Present]);
        assert!(batch.changed);
        assert_eq!(batch_reason(1, 1, &batch, true), CHANGED_REASON);
    }
}

#[test]
fn a_retry_is_refused_when_the_source_was_never_identified() {
    let (p0, p1) = (
        PathBuf::from("/tmp/flea-blind-0"),
        PathBuf::from("/tmp/flea-blind-1"),
    );
    let mut probes = vec![
        vec![present(), Look::Unknown],
        vec![Look::Gone, present()],
        vec![present()],
    ]
    .into_iter();
    let mut calls = 0usize;
    let batch = run_with(
        &[&p0, &p1],
        &[0, 1],
        false,
        |_| {
            calls += 1;
            Some(out(124, ""))
        },
        |_, _| probes.next().unwrap(),
        || T0.into(),
    );
    assert_eq!((calls, batch.changed), (1, true));
    assert_eq!(batch.states, [PathState::Gone, PathState::Present]);
}

#[test]
fn a_retry_that_exits_0_on_an_unknown_item_gives_it_the_retry_time() {
    // The check after the retry answers at once, or stays silent until the item is looked at again.
    for late in [false, true] {
        let paths = [0, 1, 2].map(|n| PathBuf::from(format!("/tmp/flea-retry-time-{n}")));
        let mut probes = vec![
            vec![present(), present(), present()],
            vec![Look::Gone, Look::Unknown, Look::Unknown],
            vec![Look::Unknown],
            vec![if late { Look::Unknown } else { Look::Gone }],
            vec![Look::Gone],
        ]
        .into_iter();
        let mut clock = vec![T0, T1].into_iter();
        let mut calls = 0usize;
        let batch = run_with(
            &[&paths[0], &paths[1], &paths[2]],
            &[0, 1, 2],
            false,
            |_| {
                calls += 1;
                Some(out(if calls == 1 { 124 } else { 0 }, ""))
            },
            |_, _| probes.next().unwrap(),
            || clock.next().unwrap().into(),
        );
        assert_eq!(calls, 2);
        if late {
            assert_eq!(batch.states[1], PathState::Unknown);
            assert_eq!(batch_reason(1, 1, &batch, true), UNKNOWN_REASON);
        } else {
            assert_eq!(
                batch.stamps,
                [T0, T1, T0],
                "only the retried item takes the retry time"
            );
        }
    }
}

#[test]
fn a_chunk_that_fails_with_every_item_gone_does_not_stop_the_batch() {
    let (p0, p1) = (
        PathBuf::from("/tmp/flea-gone-0"),
        PathBuf::from("/tmp/flea-gone-1"),
    );
    let mut probes = vec![
        vec![present()],
        vec![Look::Gone],
        vec![present()],
        vec![Look::Gone],
    ]
    .into_iter();
    let mut clock = vec![T0, T2].into_iter();
    let mut calls = 0usize;
    let batch = run_with(
        &[&p0, &p1],
        &[0, 1],
        true,
        |_| {
            calls += 1;
            Some(out(usize::from(calls == 1) as i32, ""))
        },
        |_, _| probes.next().unwrap(),
        || clock.next().unwrap().into(),
    );
    assert_eq!(
        (calls, &batch.stamps[..]),
        (2, &[T0.to_string(), T2.to_string()][..])
    );
    assert_eq!(batch.states, [PathState::Gone; 2]);
}

#[test]
fn an_unknown_item_is_named_unknown_unless_gio_gave_its_own_reason() {
    let batch = |state, changed, output| GioBatch {
        states: vec![state],
        changed,
        stamps: vec![String::new()],
        output,
    };
    for output in [
        None,
        Some(out(0, "")),
        Some(out(124, "")),
        Some(out(137, "")),
    ] {
        let ended = batch(PathState::Unknown, false, output);
        assert_eq!(batch_reason(1, 1, &ended, false), UNKNOWN_REASON);
    }
    let mut refused = out(1, "");
    refused.stderr = b"gio: Permission denied\n".to_vec();
    let complained = batch(PathState::Unknown, true, Some(refused));
    assert_eq!(
        batch_reason(1, 1, &complained, false),
        "gio: Permission denied"
    );
    let silent = batch(PathState::Present, true, Some(out(124, "")));
    assert_eq!(
        batch_reason(1, 1, &silent, false),
        "The Trash took too long to answer"
    );
    let unreached = batch(PathState::Present, false, None);
    assert_eq!(
        batch_reason(1, 1, &unreached, false),
        "the Trash could not be reached, so nothing was moved"
    );
}
