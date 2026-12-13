use super::*;
use crate::{
    backend::testdir::TestDir,
    json::{field_bool, field_usize},
};
use std::{
    os::unix::fs::symlink,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};

const WAIT: Duration = Duration::from_secs(5);
const DEADLINE: Duration = Duration::from_secs(1);
const LOCAL: &str = "1 0 8:1 / / rw - ext4 /dev/a rw\n";

fn job(path: &Path, token: usize, tx: &Sender<OpMsg>) -> Job {
    Job {
        path: path.to_owned(),
        token,
        row: 4,
        text: true,
        media: false,
        archive: None,
        tx: tx.clone(),
    }
}

fn reply(rx: &Receiver<OpMsg>) -> String {
    let OpMsg::Meta { line } = rx.recv_timeout(WAIT).expect("one meta reply") else {
        panic!("expected metadata");
    };
    line
}

fn expect_ok(rx: &Receiver<OpMsg>, token: usize) {
    let line = reply(rx);
    assert_eq!(field_usize(&line, "token"), Some(token));
    assert_eq!(field_usize(&line, "lines"), Some(1));
    assert!(!field_bool(&line, "lfailed"));
}

fn expect_failed(rx: &Receiver<OpMsg>, token: usize) {
    let line = reply(rx);
    assert_eq!(field_usize(&line, "row"), Some(4));
    assert_eq!(field_usize(&line, "token"), Some(token));
    assert!(field_bool(&line, "lfailed"));
    assert!(field_bool(&line, "afailed"));
}

#[test]
fn metadata_returns_failure_flags_if_the_worker_is_unavailable() {
    let dir = TestDir::new("meta-unavailable");
    let (tx, rx) = mpsc::channel();
    let mut workers = Workers {
        local: Some(Worker::unavailable(QUEUE)),
        ..Default::default()
    };
    workers.submit(
        Some("columns"),
        job(&dir.file("file.txt", "one\n"), 13, &tx),
    );
    expect_failed(&rx, 13);
}

fn fixture_worker(
    deadline: Duration,
    before_read: impl Fn(usize, &Path) + Send + Sync + 'static,
) -> Worker<Probe> {
    let before_read = Arc::new(before_read);
    Worker::start(QUEUE, move |(job, key): Probe| {
        let token = job.token;
        let before_read = before_read.clone();
        job.run_with(key, deadline, move |path, text, media, archive| {
            before_read(token, path);
            read(path, text, media, archive)
        });
    })
}

#[test]
fn a_regular_row_swapped_to_a_symlink_cannot_park_the_local_mailbox() {
    swapped_path(false);
}

#[test]
fn an_intermediate_directory_swapped_to_a_symlink_cannot_park_the_local_mailbox() {
    swapped_path(true);
}

fn swapped_path(parent: bool) {
    let dir = TestDir::new("meta-swap");
    let local = dir.file("local.txt", "one\n");
    let original_parent = dir.dir("original");
    let original = dir.file("original/row.txt", "before\n");
    let parked_parent = dir.dir("parked-mount");
    let parked = dir.file("parked-mount/row.txt", "after\n");
    let (replace, replacement) = if parent {
        (&original_parent, &parked_parent)
    } else {
        (&original, &parked)
    };
    let _body = iomount::test_hold_body(remote_mount(&parked_parent));
    let (tx, rx) = mpsc::channel();
    let (started, arrived) = mpsc::channel();
    let (swapped, resume) = mpsc::channel();
    let (resolved, target) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let resume = Mutex::new(resume);
    let blocked = Mutex::new(blocked);
    let mut workers = Workers {
        local: Some(fixture_worker(DEADLINE, move |token, path| {
            if token == 1 {
                started.send(()).unwrap();
                resume.lock().unwrap().recv_timeout(WAIT).unwrap();
                resolved.send(path.canonicalize().unwrap()).unwrap();
                blocked.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
        })),
        ..Default::default()
    };
    workers.submit(Some("columns"), job(&original, 1, &tx));
    arrived.recv_timeout(WAIT).unwrap();
    let moved = dir.join("moved");
    dir.assert_contains(replace);
    dir.assert_contains(&moved);
    std::fs::rename(replace, &moved).unwrap();
    symlink(replacement, replace).unwrap();
    swapped.send(()).unwrap();
    assert_eq!(target.recv_timeout(WAIT).unwrap(), parked);
    workers.submit(Some("columns"), job(&local, 2, &tx));
    expect_failed(&rx, 1);
    expect_ok(&rx, 2);
    release.send(()).unwrap();
    drop(tx);
    assert!(matches!(
        rx.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

fn remote_mount(path: &Path) -> String {
    format!(
        "{LOCAL}2 1 0:2 / {} rw - nfs4 server:/a rw\n",
        path.display()
    )
}

#[test]
fn healthy_remote_probes_serialize_and_supersede_queued_cursor_moves() {
    let dir = TestDir::new("meta-remote-healthy");
    let path = dir.file("row.txt", "one\n");
    let _body = iomount::test_hold_body(remote_mount(dir.path()));
    let (tx, rx) = mpsc::channel();
    let (start, started) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let mut workers = Workers {
        remote: Some(fixture_worker(WAIT, move |token, _| {
            start.send(token).unwrap();
            if token == 1 {
                blocked.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
        })),
        ..Default::default()
    };
    workers.submit(Some("quickLook"), job(&path, 1, &tx));
    assert_eq!(started.recv_timeout(WAIT).unwrap(), 1);
    for token in 2..=4 {
        workers.submit(Some("quickLook"), job(&path, token, &tx));
    }
    expect_failed(&rx, 2);
    expect_failed(&rx, 3);
    assert!(started.try_recv().is_err());
    release.send(()).unwrap();
    expect_ok(&rx, 1);
    assert_eq!(started.recv_timeout(WAIT).unwrap(), 4);
    expect_ok(&rx, 4);
    assert!(rx.try_recv().is_err());
}

#[test]
fn stalled_symlink_siblings_share_backoff_and_leave_unrelated_rows_healthy() {
    let dir = TestDir::new("meta-local-stuck");
    let dead = dir.dir("dead");
    let siblings = dir.dir("siblings");
    let remote = dir.dir("healthy-mount");
    let remote_file = dir.file("healthy-mount/row.txt", "one\n");
    let local_file = dir.file("siblings/local.txt", "one\n");
    let other_file = dir.file("dead/healthy.txt", "one\n");
    let healthy_link = siblings.join("healthy-link.txt");
    let healthy_target = dir.file("healthy.txt", "one\n");
    symlink(&healthy_target, &healthy_link).unwrap();
    let _body = iomount::test_hold_body(remote_mount(&remote));
    let links: Vec<_> = (0..35)
        .map(|token| {
            let link = siblings.join(format!("link{token}.txt"));
            symlink(format!("../dead/f{token}"), &link).unwrap();
            link
        })
        .collect();
    let (local_tx, local_rx) = mpsc::channel();
    let (remote_tx, remote_rx) = mpsc::channel();
    let (started, arrived) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let invocations = Arc::new(AtomicUsize::new(0));
    let observed = invocations.clone();
    let mut workers = Workers {
        local: Some(fixture_worker(DEADLINE, move |token, _| {
            if token < 35 {
                observed.fetch_add(1, Ordering::Relaxed);
            }
            if token == 0 {
                started.send(()).unwrap();
                let _ = blocked.lock().unwrap().recv_timeout(WAIT);
            }
        })),
        ..Default::default()
    };
    workers.submit(None, job(&links[0], 0, &local_tx));
    arrived.recv_timeout(WAIT).unwrap();
    expect_failed(&local_rx, 0);
    let key = ProbeKey::LinkTarget(dead);
    assert!(key.is_stuck());
    assert_eq!(LOCAL_PROBES.lock().unwrap().get(&key), Some(&1));

    workers.submit(None, job(&remote_file, 36, &remote_tx));
    for (token, link) in links.iter().enumerate().skip(1) {
        workers.submit(None, job(link, token, &local_tx));
        expect_failed(&local_rx, token);
    }
    workers.submit(None, job(&local_file, 35, &local_tx));
    expect_ok(&local_rx, 35);
    expect_ok(&remote_rx, 36);
    workers.submit(None, job(&other_file, 37, &local_tx));
    expect_ok(&local_rx, 37);
    workers.submit(None, job(&healthy_link, 38, &local_tx));
    expect_ok(&local_rx, 38);
    assert_eq!(invocations.load(Ordering::Relaxed), 1);
    drop(release);
}

#[test]
fn a_stalled_remote_probe_only_marks_its_own_mount_stuck() {
    let dir = TestDir::new("meta-remote-stuck");
    let a = dir.dir("mount-a");
    let b = dir.dir("mount-b");
    let local = dir.file("local.txt", "one\n");
    let links = dir.dir("links");
    let blocked_link = links.join("blocked-link.txt");
    symlink("../mount-a/blocked.txt", &blocked_link).unwrap();
    let healthy = dir.file("mount-b/healthy.txt", "one\n");
    let body = format!(
        "{}3 1 0:3 / {} rw - fuse.sshfs server:/b rw\n",
        remote_mount(&a),
        b.display()
    );
    let _body = iomount::test_hold_body(body);
    let (tx, rx) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let refused_invocations = Arc::new(AtomicUsize::new(0));
    let observed = refused_invocations.clone();
    let mut workers = Workers {
        remote: Some(fixture_worker(DEADLINE, move |token, _| {
            if token == 2 {
                observed.fetch_add(1, Ordering::Relaxed);
            }
            if token == 1 {
                let _ = blocked.lock().unwrap().recv_timeout(WAIT);
            }
        })),
        ..Default::default()
    };
    workers.submit(None, job(&blocked_link, 1, &tx));
    expect_failed(&rx, 1);
    assert!(iomount::is_stuck(&a, iomount::STUCK_TTL));
    assert_eq!(
        REMOTE_PROBES
            .lock()
            .unwrap()
            .get(&ProbeKey::Mount(a.clone())),
        Some(&1)
    );
    workers.submit(None, job(&a.join("rejected.txt"), 2, &tx));
    expect_failed(&rx, 2);
    assert_eq!(refused_invocations.load(Ordering::Relaxed), 0);
    workers.submit(None, job(&healthy, 3, &tx));
    expect_ok(&rx, 3);
    workers.submit(None, job(&local, 4, &tx));
    expect_ok(&rx, 4);
    drop(release);
    iomount::clear_stuck(&a);
}
