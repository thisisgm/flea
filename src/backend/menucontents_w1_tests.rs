// Wave 1 deterministic regression tests for shared per-mount remote worker permits, exact deadlines, and local root identity.
use super::remote::{remote_wait_with, RemoteDone, RemoteMsg, RemoteShared};
use super::seams::{on_after_local_walk, on_before_local_walk};
use super::*;
use crate::backend::menu_actions::remote::{
    active_counts, test_seams::MultiHoldGuard, MAX_WORKERS_PER_MOUNT,
};
use crate::backend::testdir::TestDir;
use crate::json::field_bool;
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;

fn mount_body_two(a: &std::path::Path, b: &std::path::Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/a rw\n31 1 0:46 / {} rw - cifs //s/b rw\n",
        a.display(),
        b.display()
    )
}

#[test]
fn gate3_remote_worker_permits_cap_per_mount_without_starving_unrelated_mounts() {
    let sandbox = TestDir::new("w1-remote-permits");
    let mount_a = sandbox.dir("mount_a");
    let mount_b = sandbox.dir("mount_b");
    let folder_a = sandbox.dir("mount_a/dir");
    sandbox.file("mount_a/dir/f1", "12345");
    let folder_b = sandbox.dir("mount_b/dir");
    sandbox.file("mount_b/dir/f2", "abcdef");
    let sel_a = Selected::inspect(folder_a.to_str().unwrap()).unwrap();
    let sel_b = Selected::inspect(folder_b.to_str().unwrap()).unwrap();

    let body_text = mount_body_two(&mount_a, &mount_b);
    let _body = crate::backend::iomount::test_hold_body(body_text.clone());
    let hold_a = MultiHoldGuard::install(folder_a.clone(), Some(mount_a.clone()));

    // Spawn 2 cancelled remote walks on mount A that remain held inside the worker syscall.
    for iter in 1..=MAX_WORKERS_PER_MOUNT {
        let before = hold_a.entries();
        assert_eq!(before + 1, iter);
        let base = Cancellation::default();
        let cancel = base.next();
        let sel = sel_a.clone();
        let thread_body = body_text.clone();
        let (tx, rx) = channel();
        let waiter = std::thread::spawn(move || {
            let _body = crate::backend::iomount::test_hold_body(thread_body);
            serve_with_deadline(
                r#"{"c":"menuaction","op":"contents","id":4}"#,
                4,
                &[sel],
                &tx,
                &cancel,
                Duration::from_secs(5),
            );
            rx.try_iter().count()
        });
        // Even if the worker enters the gate before this thread reaches wait_entries, waiting for the 1-based iteration succeeds.
        if iter == 1 {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while hold_a.entries() < iter && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
        }
        hold_a.wait_entries(iter, Duration::from_secs(2));
        let _ = base.next();
        assert_eq!(waiter.join().unwrap(), 1);
    }

    assert_eq!(active_counts(&mount_a).0, MAX_WORKERS_PER_MOUNT);
    assert_eq!(hold_a.entries(), MAX_WORKERS_PER_MOUNT);

    // A 3rd request on mount A returns promptly at capacity with a partial floor and spawns no 3rd worker.
    let (tx3, rx3) = channel();
    let cancel3 = Cancellation::default().next();
    assert!(serve_with_deadline(
        r#"{"c":"menuaction","op":"contents","id":4}"#,
        4,
        std::slice::from_ref(&sel_a),
        &tx3,
        &cancel3,
        Duration::from_secs(5),
    ));
    let line3 = match rx3.try_recv().unwrap() {
        OpMsg::Meta { line } => line,
        _ => panic!("expected menu line"),
    };
    assert!(
        field_bool(&line3, "ok") && field_bool(&line3, "done") && field_bool(&line3, "partial")
    );
    assert_eq!(
        hold_a.entries(),
        MAX_WORKERS_PER_MOUNT,
        "no 3rd worker spawned"
    );

    // Multi-select remote properties ALSO shares the same per-mount permit budget on mount A!
    let plain_a = sandbox.file("mount_a/plain", "z");
    let sel_multi_a = [
        sel_a.clone(),
        Selected::inspect(plain_a.to_str().unwrap()).unwrap(),
    ];
    let (tx_m, rx_m) = channel();
    let cancel_m = Cancellation::default().next();
    assert!(crate::backend::menuproperties::serve(
        r#"{"op":"properties","id":7}"#,
        7,
        &sel_multi_a,
        &tx_m,
        &cancel_m,
    ));
    let line_m = match rx_m.try_recv().unwrap() {
        OpMsg::Meta { line } => line,
        _ => panic!("expected menu line"),
    };
    assert!(
        field_bool(&line_m, "ok") && field_bool(&line_m, "done") && field_bool(&line_m, "partial")
    );
    assert_eq!(hold_a.entries(), MAX_WORKERS_PER_MOUNT);

    // Unrelated mount B is NOT starved while mount A is at capacity.
    let (tx_b, rx_b) = channel();
    let cancel_b = Cancellation::default().next();
    assert!(serve_with_deadline(
        r#"{"c":"menuaction","op":"contents","id":5}"#,
        5,
        &[sel_b],
        &tx_b,
        &cancel_b,
        Duration::from_secs(5),
    ));
    let line_b = match rx_b.try_recv().unwrap() {
        OpMsg::Meta { line } => line,
        _ => panic!("expected menu line"),
    };
    assert!(
        field_bool(&line_b, "ok") && field_bool(&line_b, "done") && !field_bool(&line_b, "partial")
    );

    // Releasing mount A lets both workers exit and drops active worker permits back to 0.
    hold_a.release();
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while active_counts(&mount_a).0 > 0 && std::time::Instant::now() < until {
        std::thread::yield_now();
    }
    assert_eq!(
        active_counts(&mount_a).0,
        0,
        "permits drop to 0 after worker exit"
    );
}

#[test]
fn gate3_remote_wait_enforces_exact_deadline_and_cancel_with_one_terminal_reply() {
    let deadline = Duration::from_millis(100);

    // Case 1: Queued exact Done when clock is already AT the deadline -> MUST return partial floor, never exact.
    let (tx, rx) = channel();
    let exact = Tally {
        bytes: 4096,
        items: 5,
        partial: false,
        linked: false,
    };
    tx.send(RemoteMsg::Done(Ok(RemoteDone {
        tally: exact,
        cancelled: false,
    })))
    .unwrap();
    let shared = Arc::new(RemoteShared::new(PathBuf::from("/mnt/nfs/d")));
    let cancel = Cancellation::default().next();
    let mut replies = Vec::new();
    let ok = remote_wait_with(&cancel, &shared, rx, deadline, || deadline, "", &mut |r| {
        replies.push(r.unwrap());
        true
    });
    assert!(ok);
    assert_eq!(replies.len(), 1, "strictly one terminal reply");
    assert!(replies[0].done && replies[0].tally.partial && !replies[0].cancelled);

    // Case 2: Clock starts at 90ms (< deadline), crosses to 100ms right as Done arrives -> partial floor preserving latest tally.
    let (tx, rx) = channel();
    tx.send(RemoteMsg::Done(Ok(RemoteDone {
        tally: exact,
        cancelled: false,
    })))
    .unwrap();
    let shared = Arc::new(RemoteShared::new(PathBuf::from("/mnt/nfs/d")));
    let ticks = Cell::new(0u32);
    let mut replies = Vec::new();
    remote_wait_with(
        &cancel,
        &shared,
        rx,
        deadline,
        || {
            let step = ticks.get();
            ticks.set(step + 1);
            if step == 0 {
                Duration::from_millis(90)
            } else {
                deadline
            }
        },
        "",
        &mut |r| {
            replies.push(r.unwrap());
            true
        },
    );
    assert_eq!(replies.len(), 1);
    assert!(replies[0].done && replies[0].tally.partial);
    assert_eq!(replies[0].tally.bytes, 4096);
    assert_eq!(replies[0].tally.items, 5);

    // Case 3: Clock strictly before deadline -> exact Done succeeds once.
    let (tx, rx) = channel();
    tx.send(RemoteMsg::Done(Ok(RemoteDone {
        tally: exact,
        cancelled: false,
    })))
    .unwrap();
    let shared = Arc::new(RemoteShared::new(PathBuf::from("/mnt/nfs/d")));
    let mut replies = Vec::new();
    remote_wait_with(
        &cancel,
        &shared,
        rx,
        deadline,
        || Duration::from_millis(50),
        "",
        &mut |r| {
            replies.push(r.unwrap());
            true
        },
    );
    assert_eq!(replies.len(), 1);
    assert!(replies[0].done && !replies[0].tally.partial && replies[0].tally.items == 5);

    // Case 4: Cancelled before wait even with queued Done -> cancelled terminal reply, never exact done.
    let (tx, rx) = channel();
    tx.send(RemoteMsg::Done(Ok(RemoteDone {
        tally: exact,
        cancelled: false,
    })))
    .unwrap();
    let cancelled = Cancellation::default().next();
    let _ = cancelled.next();
    let shared = Arc::new(RemoteShared::new(PathBuf::from("/mnt/nfs/d")));
    let mut replies = Vec::new();
    remote_wait_with(
        &cancelled,
        &shared,
        rx,
        deadline,
        || Duration::from_millis(10),
        "",
        &mut |r| {
            replies.push(r.unwrap());
            true
        },
    );
    assert_eq!(replies.len(), 1);
    assert!(replies[0].cancelled && !replies[0].done && replies[0].tally.partial);
}

#[test]
fn gate5_local_root_replacement_at_open_or_completion_never_publishes_exact_total() {
    let sandbox = TestDir::new("w1-root-identity");
    let root = sandbox.dir("root");
    fs::write(root.join("a.txt"), "abc").unwrap();
    let replacement = sandbox.dir("replacement");
    fs::write(replacement.join("huge.bin"), "x".repeat(4096)).unwrap();

    // Case 1: Root replaced between item.current() and walk open.
    let item = Selected::inspect(root.to_str().unwrap()).unwrap();
    let backup = sandbox.join("old-root");
    let repl_clone = replacement.clone();
    let backup_clone = backup.clone();
    on_before_local_walk(move |path| {
        fs::rename(path, &backup_clone).unwrap();
        fs::rename(&repl_clone, path).unwrap();
    });
    let cancel = Cancellation::default().next();
    let mut outcomes = Vec::new();
    count_local(&item, &cancel, &mut |res| {
        outcomes.push(res);
        true
    });
    assert_eq!(outcomes.len(), 1);
    let counted = outcomes.pop().unwrap().unwrap();
    assert!(counted.done && !counted.cancelled && counted.tally.partial);
    assert_eq!((counted.tally.items, counted.tally.bytes), (0, 0));

    // Case 2: Root replaced right after walk completes before final verification.
    let root2 = sandbox.dir("root2");
    fs::write(root2.join("one.txt"), "123").unwrap();
    let repl2 = sandbox.dir("replacement2");
    let backup2 = sandbox.join("old-root2");
    let item2 = Selected::inspect(root2.to_str().unwrap()).unwrap();
    on_after_local_walk(move |path| {
        fs::rename(path, &backup2).unwrap();
        fs::rename(&repl2, path).unwrap();
    });
    let mut outcomes2 = Vec::new();
    count_local(&item2, &cancel, &mut |res| {
        outcomes2.push(res);
        true
    });
    assert!(
        outcomes2.last().unwrap().is_err(),
        "root replaced before completion must refuse rather than publish exact total"
    );
}
