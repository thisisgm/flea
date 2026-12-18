use super::*;
use crate::backend::{events, run::mailbox::Worker, testdir::TestDir};
use std::{os::unix::fs::symlink, path::Path, sync::mpsc, thread};

#[test]
fn stalled_symlink_peek_times_out_by_mount_and_a_healthy_sibling_answers() {
    let root = TestDir::new("peek-symlink-timeout");
    let remote = root.dir("remote");
    let healthy = root.dir("healthy");
    root.file("healthy/visible.txt", "");
    let link = root.path().join("link");
    symlink("remote", &link).unwrap();
    let body: Arc<str> = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - nfs server:/remote rw\n",
        remote.display()
    )
    .into();
    let (tx, replies) = events::channel();
    let (started, entered) = mpsc::channel();
    let (release, parked) = mpsc::channel();
    let job = jobs(tx);
    let worker = Worker::start(
        QUEUE,
        move |(job, parked): (Job, Option<mpsc::Receiver<()>>)| {
            let started = started.clone();
            job.run_with(Ok(body.clone()), Duration::from_secs(1), move |job| {
                if let Some(parked) = parked {
                    started.send(()).unwrap();
                    let _ = parked.recv();
                    return job.reply("late");
                }
                job.scan()
            });
        },
    );
    let wait = Duration::from_secs(10);
    assert!(matches!(
        worker.submit(None, (job(&link), Some(parked))),
        Ok(None)
    ));
    entered.recv_timeout(wait).unwrap();
    assert!(matches!(
        worker.submit(None, (job(&healthy), None)),
        Ok(None)
    ));

    let Event::PeekResult(failed) = replies.recv_timeout(wait).unwrap() else {
        panic!("expected a failed peek reply");
    };
    assert_eq!(failed, job(&link).reply("failed"));
    assert!(iomount::is_stuck(&remote, iomount::STUCK_TTL));
    assert!(!ProbeKey::Local(root.path().to_owned()).is_stuck());
    let Event::PeekResult(answer) = replies.recv_timeout(wait).unwrap() else {
        panic!("expected a healthy peek reply");
    };
    assert_visible(&answer, &healthy);
    release.send(()).unwrap();
    iomount::clear_stuck(&remote);
}

#[test]
fn slow_local_peek_runs_inline_and_leaves_siblings_available() {
    let root = TestDir::new("peek-local-inline");
    let slow = root.dir("slow");
    let healthy = root.dir("healthy");
    root.file("slow/visible.txt", "");
    root.file("healthy/visible.txt", "");
    let body: Arc<str> = "1 0 8:1 / / rw - ext4 /dev/a rw\n".into();
    let (tx, replies) = events::channel();
    let job = jobs(tx);
    let (started, entered) = mpsc::channel();
    let (release, parked) = mpsc::channel();
    let deadline = Duration::from_secs(1);
    let wait = Duration::from_secs(10);
    let worker = Worker::start(
        QUEUE,
        move |(job, parked): (Job, Option<mpsc::Receiver<()>>)| {
            let caller = thread::current().id();
            let started = started.clone();
            job.run_with(Ok(body.clone()), deadline, move |job| {
                if let Some(parked) = parked {
                    started.send((caller, thread::current().id())).unwrap();
                    parked.recv_timeout(wait).unwrap();
                }
                job.scan()
            });
        },
    );
    assert!(matches!(
        worker.submit(None, (job(&slow), Some(parked))),
        Ok(None)
    ));
    let (caller, scanner) = entered.recv_timeout(wait).unwrap();
    assert_eq!(caller, scanner);
    assert!(matches!(
        worker.submit(None, (job(&healthy), None)),
        Ok(None)
    ));
    assert!(matches!(
        replies.recv_timeout(deadline + Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    release.send(()).unwrap();
    for path in [&slow, &healthy] {
        let Event::PeekResult(answer) = replies.recv_timeout(wait).unwrap() else {
            panic!("expected a local peek reply");
        };
        assert_visible(&answer, path);
    }
    assert!(!ProbeKey::Local(root.path().to_owned()).is_stuck());
}

fn jobs(tx: Sender<Event>) -> impl Fn(&Path) -> Job {
    let mime = Arc::new(Db::load());
    let icons = Arc::new(Names::load());
    move |path| Job {
        path: path.to_str().unwrap().into(),
        first: 10,
        details: false,
        folder_mtimes: false,
        hidden: false,
        order: Order::wire(false, None, false).unwrap(),
        focus: String::new(),
        watch: None,
        tx: tx.clone(),
        mime: mime.clone(),
        icons: icons.clone(),
    }
}

fn assert_visible(answer: &str, path: &Path) {
    assert_eq!(
        crate::json::field_str(answer, "path").as_deref(),
        path.to_str()
    );
    assert!(!crate::json::field_bool(answer, "failed"));
    assert!(answer.contains(r#""n":"visible.txt""#));
}
