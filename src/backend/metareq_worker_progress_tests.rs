use super::*;
use std::time::Instant;

#[test]
fn a_newer_slot_request_cancels_an_in_flight_remote_progress_read() {
    let dir = TestDir::new("meta-remote-slot-cancel");
    let mount_a = dir.dir("mount-a");
    let mount_b = dir.dir("mount-b");
    let slow_zip = dir.file("mount-a/slow.zip", "one\n");
    let quick_pic = dir.file("mount-b/pic.txt", "one\n");
    let body = format!(
        "{}3 1 0:3 / {} rw - fuse.sshfs server:/b rw\n",
        remote_mount(&mount_a),
        mount_b.display()
    );
    let _body = iomount::test_hold_body(body);
    let (tx, rx) = mpsc::channel();
    let (started, arrived) = mpsc::channel();
    let beats_run = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&beats_run);
    let remote = Worker::start(QUEUE, move |(job, key, cancel): Probe| {
        let token = job.token;
        let started = started.clone();
        let observed = Arc::clone(&observed);
        job.run_with_progress(
            key,
            Duration::from_millis(500),
            Duration::from_secs(5),
            cancel,
            move |path, text, media, archive, progress| {
                if token == 1 {
                    let _ = started.send(());
                    for _ in 0..60 {
                        std::thread::sleep(Duration::from_millis(40));
                        observed.fetch_add(1, Ordering::Relaxed);
                        if !progress() {
                            return Meta {
                                archive_failed: true,
                                ..Meta::empty()
                            };
                        }
                    }
                }
                read(path, text, media, archive)
            },
        );
    });
    let mut workers = lanes(None, Some(remote));
    workers.submit(Some("columns"), job(&slow_zip, 1, &tx));
    arrived.recv_timeout(WAIT).unwrap();
    let t0 = Instant::now();
    workers.submit(Some("columns"), job(&quick_pic, 2, &tx));
    expect_failed(&rx, 1);
    expect_ok(&rx, 2);
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "superseded remote read blocked next preview for {elapsed:?}"
    );
    assert!(
        beats_run.load(Ordering::Relaxed) < 10,
        "in-flight read should abort promptly, ran {} beats",
        beats_run.load(Ordering::Relaxed)
    );
    assert!(!iomount::is_stuck(&mount_a, iomount::STUCK_TTL));
}

#[test]
fn an_unslotted_remote_progress_read_stops_at_the_total_wall_time_cap() {
    let dir = TestDir::new("meta-remote-total-cap");
    let mount_a = dir.dir("mount-a");
    let mount_b = dir.dir("mount-b");
    let slow_zip = dir.file("mount-a/slow.zip", "one\n");
    let quick_pic = dir.file("mount-b/pic.txt", "one\n");
    let body = format!(
        "{}3 1 0:3 / {} rw - fuse.sshfs server:/b rw\n",
        remote_mount(&mount_a),
        mount_b.display()
    );
    let _body = iomount::test_hold_body(body);
    let (tx, rx) = mpsc::channel();
    let beats_run = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&beats_run);
    let remote = Worker::start(QUEUE, move |(job, key, cancel): Probe| {
        let token = job.token;
        let observed = Arc::clone(&observed);
        job.run_with_progress(
            key,
            Duration::from_millis(250),
            Duration::from_millis(450),
            cancel,
            move |path, text, media, archive, progress| {
                if token == 1 {
                    for _ in 0..80 {
                        std::thread::sleep(Duration::from_millis(40));
                        observed.fetch_add(1, Ordering::Relaxed);
                        if !progress() {
                            return Meta {
                                archive_failed: true,
                                ..Meta::empty()
                            };
                        }
                    }
                }
                read(path, text, media, archive)
            },
        );
    });
    let mut workers = lanes(None, Some(remote));
    let t0 = Instant::now();
    workers.submit(None, job(&slow_zip, 1, &tx));
    workers.submit(None, job(&quick_pic, 2, &tx));
    expect_failed(&rx, 1);
    expect_ok(&rx, 2);
    let elapsed = t0.elapsed();
    assert!(
        elapsed >= Duration::from_millis(400) && elapsed < Duration::from_millis(1200),
        "unslotted remote read should stop near total wall-time cap, took {elapsed:?}"
    );
    assert!(
        beats_run.load(Ordering::Relaxed) < 30,
        "total wall-time cap did not stop progress loop: {} beats",
        beats_run.load(Ordering::Relaxed)
    );
    assert!(
        !iomount::is_stuck(&mount_a, iomount::STUCK_TTL),
        "hitting total wall-time cap on an active server must not mark the mount stuck"
    );
}

#[test]
fn silence_timeout_still_marks_mount_stuck_when_total_cap_is_larger() {
    let dir = TestDir::new("meta-remote-silence-stuck");
    let mount = dir.dir("mount-silent");
    let target = dir.file("mount-silent/hang.zip", "one\n");
    let _body = iomount::test_hold_body(remote_mount(&mount));
    let (tx, rx) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Arc::new(Mutex::new(blocked));
    let remote = Worker::start(QUEUE, move |(job, key, cancel): Probe| {
        let blocked = Arc::clone(&blocked);
        job.run_with_progress(
            key,
            Duration::from_millis(150),
            Duration::from_millis(800),
            cancel,
            move |path, text, media, archive, _| {
                let _ = blocked.lock().unwrap().recv_timeout(WAIT);
                read(path, text, media, archive)
            },
        );
    });
    let mut workers = lanes(None, Some(remote));
    workers.submit(None, job(&target, 1, &tx));
    expect_failed(&rx, 1);
    assert!(iomount::is_stuck(&mount, iomount::STUCK_TTL));
    drop(release);
    iomount::clear_stuck(&mount);
}
