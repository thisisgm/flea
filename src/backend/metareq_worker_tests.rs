use super::*;
use crate::{
    backend::testdir::TestDir,
    json::{field_bool, field_usize},
};
use std::{
    os::unix::fs::symlink,
    sync::mpsc::{self, Receiver, Sender},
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

#[test]
fn a_stalled_link_follow_times_out_without_holding_local_metadata() {
    let dir = TestDir::new("meta-link");
    let local = dir.file("local.txt", "one\n");
    let link = dir.join("link.txt");
    symlink(&local, &link).unwrap();
    let _body = iomount::test_hold_body(LOCAL.into());
    let (tx, rx) = mpsc::channel();
    let (arrive, arrived) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let (done, returned) = mpsc::channel();
    let fixture = Mutex::new(Some((arrive, blocked, done)));
    let mut workers = Workers {
        local: Some(Worker::start(QUEUE, move |job: Job| {
            let hook = (job.token == 1).then(|| fixture.lock().unwrap().take().unwrap());
            job.run_with(
                Arc::from(LOCAL),
                DEADLINE,
                move |path, text, media, archive| {
                    let done = hook.map(|(arrive, blocked, done)| {
                        arrive.send(()).unwrap();
                        blocked.recv_timeout(WAIT).unwrap();
                        done
                    });
                    let meta = read(path, text, media, archive);
                    if let Some(done) = done {
                        done.send(()).unwrap();
                    }
                    meta
                },
            );
        })),
        ..Default::default()
    };
    workers.submit(Some("columns"), job(&link, 1, &tx));
    arrived.recv_timeout(WAIT).unwrap();
    workers.submit(Some("columns"), job(&local, 2, &tx));
    expect_ok(&rx, 2);
    expect_failed(&rx, 1);
    release.send(()).unwrap();
    returned.recv_timeout(WAIT).unwrap();
    drop(tx);
    assert!(matches!(
        rx.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn two_stalled_remote_probes_only_exhaust_their_own_mount() {
    let dir = TestDir::new("meta-remote");
    let a = dir.dir("mount-a");
    let b = dir.dir("mount-b");
    let local = dir.file("local.txt", "one\n");
    let healthy = b.join("healthy.txt");
    std::fs::write(&healthy, "one\n").unwrap();
    let body = format!(
        "{LOCAL}2 1 0:2 / {} rw - nfs4 server:/a rw\n3 1 0:3 / {} rw - fuse.sshfs server:/b rw\n",
        a.display(),
        b.display()
    );
    let _body = iomount::test_hold_body(body.clone());
    let body: Arc<str> = body.into();
    let (tx, rx) = mpsc::channel();
    let (arrive, arrived) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Arc::new(Mutex::new(blocked));
    let mut workers = Workers {
        remote: Some(Worker::start(QUEUE, move |job: Job| {
            let token = job.token;
            let arrive = arrive.clone();
            let blocked = blocked.clone();
            job.run_with(body.clone(), DEADLINE, move |path, text, media, archive| {
                if token < 3 {
                    arrive.send(token).unwrap();
                    let _ = blocked.lock().unwrap().recv_timeout(WAIT);
                }
                read(path, text, media, archive)
            });
        })),
        ..Default::default()
    };
    for token in [1, 2] {
        workers.submit(None, job(&a.join("blocked.txt"), token, &tx));
        assert_eq!(arrived.recv_timeout(WAIT).unwrap(), token);
    }
    workers.submit(None, job(&a.join("rejected.txt"), 3, &tx));
    expect_failed(&rx, 3);
    workers.submit(None, job(&healthy, 4, &tx));
    expect_ok(&rx, 4);
    workers.submit(None, job(&local, 5, &tx));
    expect_ok(&rx, 5);
    let failures = [reply(&rx), reply(&rx)];
    let mut tokens = failures.map(|line| {
        assert!(field_bool(&line, "lfailed") && field_bool(&line, "afailed"));
        field_usize(&line, "token").unwrap()
    });
    tokens.sort_unstable();
    assert_eq!(tokens, [1, 2]);
    let probes = PROBES.lock().unwrap();
    assert_eq!(probes.get(&ProbeKey::Mount(a)), Some(&2));
    drop(probes);
    drop(release);
}
