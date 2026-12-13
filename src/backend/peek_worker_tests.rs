use super::*;
use crate::backend::{events, run::mailbox::Worker, testdir::TestDir};
use std::{os::unix::fs::symlink, path::Path, sync::mpsc};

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
    let mime = Arc::new(Db::load());
    let icons = Arc::new(Names::load());
    let job = |path: &Path| Job {
        path: path.to_str().unwrap().into(),
        first: 10,
        details: false,
        hidden: false,
        order: Order::wire(false, None, false).unwrap(),
        focus: String::new(),
        watch: None,
        tx: tx.clone(),
        mime: mime.clone(),
        icons: icons.clone(),
    };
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
    let Event::PeekResult(answer) = replies.recv_timeout(wait).unwrap() else {
        panic!("expected a healthy peek reply");
    };
    assert_eq!(
        crate::json::field_str(&answer, "path").as_deref(),
        healthy.to_str()
    );
    assert!(!crate::json::field_bool(&answer, "failed"));
    assert!(answer.contains(r#""n":"visible.txt""#));
    release.send(()).unwrap();
    iomount::clear_stuck(&remote);
}
