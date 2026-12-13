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
    let mut workers = lanes(Some(Worker::unavailable(QUEUE)), None);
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
    fixture_probe(deadline, |_| {}, before_read)
}

fn lanes(local: Option<Worker<Probe>>, remote: Option<Worker<Probe>>) -> Workers {
    Workers {
        lanes: Lanes { local, remote },
        ..Default::default()
    }
}

fn fixture_probe(
    deadline: Duration,
    before_classify: impl Fn(usize) + Send + Sync + 'static,
    before_read: impl Fn(usize, &Path) + Send + Sync + 'static,
) -> Worker<Probe> {
    let before_classify = Arc::new(before_classify);
    let before_read = Arc::new(before_read);
    Worker::start(QUEUE, move |(job, key, body): Probe| {
        let token = job.token;
        let before_classify = before_classify.clone();
        let before_read = before_read.clone();
        job.run_with(
            (key, body),
            deadline,
            move || before_classify(token),
            move |path, text, media, archive| {
                before_read(token, path);
                read(path, text, media, archive)
            },
        );
    })
}

#[test]
fn a_parked_classifier_leaves_dispatch_free_and_only_replies_once() {
    let dir = TestDir::new("meta-classify");
    let blocked_dir = dir.dir("blocked");
    let stalled = blocked_dir.join("symlink.txt");
    let local = dir.file("local.txt", "one\n");
    symlink(&local, &stalled).unwrap();
    let mount = dir.dir("remote");
    let remote = dir.file("remote/file.txt", "one\n");
    let (tx, rx) = mpsc::channel();
    let (remote_tx, remote_rx) = mpsc::channel();
    let (entered, parked) = mpsc::channel();
    let (release, resume) = mpsc::channel::<()>();
    let (finished, exited) = mpsc::channel();
    let (submitted, returned) = mpsc::channel();
    let resume = Mutex::new(resume);
    let reads = Arc::new(AtomicUsize::new(0));
    let observed = reads.clone();
    let worker = fixture_probe(
        DEADLINE,
        move |token| {
            if token == 1 {
                entered.send(()).unwrap();
                resume.lock().unwrap().recv().unwrap();
                finished.send(()).unwrap();
            }
        },
        move |token, _| {
            if token == 1 {
                observed.fetch_add(1, Ordering::Relaxed);
            }
        },
    );
    let dispatch = std::thread::spawn(move || {
        let _body = iomount::test_hold_body(remote_mount(&mount));
        let mut workers = lanes(Some(worker), None);
        workers.submit(None, job(&stalled, 1, &tx));
        workers.submit(None, job(&local, 2, &tx));
        workers.submit(None, job(&remote, 3, &remote_tx));
        submitted
            .send(workers)
            .unwrap_or_else(|_| panic!("dispatch receiver dropped"));
    });
    parked.recv_timeout(WAIT).unwrap();
    let _workers = returned
        .recv_timeout(WAIT)
        .expect("submit returned while classifier parked");
    expect_ok(&remote_rx, 3);
    expect_failed(&rx, 1);
    expect_ok(&rx, 2);
    let key = ProbeKey::Local(blocked_dir);
    assert!(key.is_stuck());
    assert_eq!(LOCAL_PROBES.lock().unwrap().get(&key), Some(&1));
    release.send(()).unwrap();
    exited.recv_timeout(WAIT).unwrap();
    assert!(matches!(
        rx.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    dispatch.join().unwrap();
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
    let mut workers = lanes(
        Some(fixture_worker(DEADLINE, move |token, path| {
            if token == 1 {
                started.send(()).unwrap();
                resume.lock().unwrap().recv_timeout(WAIT).unwrap();
                resolved.send(path.canonicalize().unwrap()).unwrap();
                blocked.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
        })),
        None,
    );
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
    let mut workers = lanes(
        None,
        Some(fixture_worker(WAIT, move |token, _| {
            start.send(token).unwrap();
            if token == 1 {
                blocked.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
        })),
    );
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
    dir.dir("elsewhere");
    let other_file = dir.file("elsewhere/healthy.txt", "one\n");
    let healthy_link = siblings.join("healthy-link.txt");
    let healthy_target = dir.file("healthy.txt", "one\n");
    symlink(&healthy_target, &healthy_link).unwrap();
    symlink("dead/f0", dir.join("chain")).unwrap();
    let _body = iomount::test_hold_body(remote_mount(&remote));
    let links: Vec<_> = (0..35)
        .map(|token| {
            let link = siblings.join(format!("link{token}.txt"));
            let target = if token == 0 {
                "../chain".into()
            } else {
                format!("../dead/f{token}")
            };
            symlink(target, &link).unwrap();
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
    let mut workers = lanes(
        Some(fixture_worker(DEADLINE, move |token, _| {
            if token < 35 || token == 39 {
                observed.fetch_add(1, Ordering::Relaxed);
            }
            if token == 0 {
                started.send(()).unwrap();
                let _ = blocked.lock().unwrap().recv_timeout(WAIT);
            }
        })),
        None,
    );
    workers.submit(None, job(&links[0], 0, &local_tx));
    arrived.recv_timeout(WAIT).unwrap();
    expect_failed(&local_rx, 0);
    let key = ProbeKey::Local(dead.clone());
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
    workers.submit(None, job(&dead.join("direct.txt"), 39, &local_tx));
    expect_failed(&local_rx, 39);
    assert_eq!(invocations.load(Ordering::Relaxed), 1);
    drop(release);
}

#[test]
fn a_stalled_remote_probe_only_marks_its_own_mount_stuck() {
    let dir = TestDir::new("meta-remote-stuck");
    let a = dir.dir("mount-a");
    let b = dir.dir("mount-b");
    let mount_link = dir.dir("links").join("nas");
    symlink("../mount-a", &mount_link).unwrap();
    let healthy = dir.file("mount-b/healthy.txt", "one\n");
    let body = format!(
        "{}3 1 0:3 / {} rw - fuse.sshfs server:/b rw\n",
        remote_mount(&a),
        b.display()
    );
    let _body = iomount::test_hold_body(body);
    let (tx, rx) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Arc::new(Mutex::new(blocked));
    let refused_invocations = Arc::new(AtomicUsize::new(0));
    let observed = refused_invocations.clone();
    let fixture = move |token, _: &Path| {
        if token == 2 {
            observed.fetch_add(1, Ordering::Relaxed);
        }
        if token == 1 {
            let _ = blocked.lock().unwrap().recv_timeout(WAIT);
        }
    };
    let mut workers = lanes(
        Some(fixture_worker(DEADLINE, fixture.clone())),
        Some(fixture_worker(DEADLINE, fixture)),
    );
    workers.submit(None, job(&mount_link.join("f0"), 1, &tx));
    expect_failed(&rx, 1);
    assert!(iomount::is_stuck(&a, iomount::STUCK_TTL));
    let key = ProbeKey::Mount(a.clone());
    assert_eq!(REMOTE_PROBES.lock().unwrap().get(&key), Some(&1));
    workers.submit(None, job(&a.join("rejected.txt"), 2, &tx));
    expect_failed(&rx, 2);
    assert_eq!(refused_invocations.load(Ordering::Relaxed), 0);
    workers.submit(None, job(&healthy, 3, &tx));
    expect_ok(&rx, 3);
    drop(release);
    iomount::clear_stuck(&a);
}

#[test]
fn a_stalled_mount_container_link_leaves_sibling_keys_available() {
    let dir = TestDir::new("meta-mount-container");
    let link = dir.join("usb");
    symlink("/mnt/usb1", &link).unwrap();
    let _body = iomount::test_hold_body(LOCAL.into());
    let (tx, rx) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let mut workers = lanes(
        Some(fixture_worker(DEADLINE, move |_, _| {
            let _ = blocked.lock().unwrap().recv_timeout(WAIT);
        })),
        None,
    );
    workers.submit(None, job(&link, 1, &tx));
    expect_failed(&rx, 1);
    assert!(ProbeKey::lexical(Path::new("/mnt/usb1"), LOCAL).is_stuck());
    assert!(!ProbeKey::lexical(Path::new("/mnt/usb2"), LOCAL).is_stuck());
    drop(release);
}
