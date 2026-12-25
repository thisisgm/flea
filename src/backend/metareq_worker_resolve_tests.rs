use super::*;

#[path = "metareq_worker_resolve_hop_tests.rs"]
mod hop_tests;

fn workers(fixtures: Fixtures) -> Workers {
    Workers {
        routing: None,
        next_order: 0,
        fixtures: Some(fixtures),
    }
}

#[test]
fn dotdot_after_a_link_routes_to_the_remote_lane_before_the_local_read() {
    let dir = TestDir::new("meta-dotdot");
    let good = dir.file("one.txt", "one\n");
    let bad = Path::new("/work/rows/bad");
    let mount = PathBuf::from("/mnt/nas");
    let direct = mount.join("f1");
    let body = Arc::<str>::from(remote_mount(&mount));
    let (entered, parked) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let (tx, rx) = mpsc::channel();
    let (good_tx, good_rx) = mpsc::channel();
    let direct_reads = Arc::new(AtomicUsize::new(0));
    let seen = direct_reads.clone();
    let remote = fixture_read(iomount::CALL_DEADLINE, move |token, path| {
        if token == 2 {
            seen.fetch_add(1, Ordering::Relaxed);
        }
        if token == 1 {
            assert_eq!(path, bad);
            entered.send(()).unwrap();
            let _ = blocked.lock().unwrap().recv_timeout(2 * WAIT);
        }
    });
    let local = Box::new(move |(job, key): Probe| {
        let good = good.clone();
        job.run_with(key, DEADLINE, move |path, text, media, archive| {
            assert_eq!(path, Path::new("/work/rows/good"));
            read(&good, text, media, archive)
        });
    });
    let mut workers = workers(Fixtures {
        mountinfo: Box::new(move || Ok(body.clone())),
        read_link: Arc::new(|path| match path.to_str() {
            Some("/work/rows/bad") => Ok(PathBuf::from("jump/../f0")),
            Some("/work/rows/jump") => Ok(PathBuf::from("/mnt/nas/sub")),
            Some("/mnt/nas" | "/mnt/nas/sub" | "/mnt/nas/f1" | "/work/rows/f0") => {
                panic!("classification entered the remote mount or collapsed dotdot early")
            }
            _ => Err(io::Error::from(io::ErrorKind::InvalidInput)),
        }),
        local_read: Some(local),
        remote: Some(Worker::start(QUEUE, remote)),
        ..Fixtures::live()
    });
    workers.submit(Some("quickLook"), job(bad, 1, &tx));
    parked.recv_timeout(WAIT).unwrap();
    workers.submit(
        Some("columns"),
        job(Path::new("/work/rows/good"), 3, &good_tx),
    );
    let OpMsg::Meta { line } = good_rx.recv_timeout(DEADLINE).unwrap() else {
        panic!("expected local metadata while the remote read was parked");
    };
    assert_eq!(field_usize(&line, "token"), Some(3));
    assert_eq!(field_usize(&line, "lines"), Some(1));
    assert!(!field_bool(&line, "lfailed"));
    assert!(rx.try_recv().is_err());
    expect_failed(&rx, 1);
    assert!(iomount::is_stuck(&mount, iomount::STUCK_TTL));
    assert!(!ProbeKey::Local("/work/rows".into()).is_stuck());
    workers.submit(None, job(&direct, 2, &tx));
    expect_failed(&rx, 2);
    assert_eq!(direct_reads.load(Ordering::Relaxed), 0);
    iomount::clear_stuck(&mount);
    drop(release);
}

#[test]
fn parked_second_link_marks_only_the_redirected_directory() {
    let dir = TestDir::new("meta-second-link");
    let good = dir.file("one.txt", "one\n");
    let link = Path::new("/local/healthy/link1");
    let target = PathBuf::from("/hung_dir");
    let link2 = target.join("link2");
    let (entered, parked) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let (finished, exited) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let (tx, rx) = mpsc::channel();
    let read_link = Arc::new(move |path: &Path| {
        if path == link {
            return Ok(link2.clone());
        }
        if path == link2 {
            entered.send(()).unwrap();
            blocked.lock().unwrap().recv_timeout(WAIT).unwrap();
            finished.send(()).unwrap();
            return Ok("unused".into());
        }
        Err(io::Error::from(io::ErrorKind::InvalidInput))
    });
    let local = Box::new(move |(job, key): Probe| {
        let good = good.clone();
        job.run_with(key, DEADLINE, move |path, text, media, archive| {
            assert_eq!(path, Path::new("/local/healthy/good.txt"));
            read(&good, text, media, archive)
        });
    });
    let mut workers = workers(Fixtures {
        mountinfo: Box::new(|| Ok(LOCAL.into())),
        read_link,
        classify_deadline: DEADLINE,
        local_read: Some(local),
        ..Fixtures::live()
    });
    workers.submit(None, job(link, 1, &tx));
    parked.recv_timeout(WAIT).unwrap();
    expect_failed(&rx, 1);
    let key = ProbeKey::Local(target);
    assert!(key.is_stuck());
    assert_eq!(active_count(&key), Some(1));
    assert!(!ProbeKey::Local("/local/healthy".into()).is_stuck());
    workers.submit(None, job(Path::new("/local/healthy/good.txt"), 2, &tx));
    expect_ok(&rx, 2);
    release.send(()).unwrap();
    exited.recv_timeout(WAIT).unwrap();
    drop(tx);
    assert!(matches!(
        rx.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn local_drive_keys_leave_the_sibling_drive_readable() {
    for container in ["/mnt", "/run/media/alice", "/media/alice", "/test-mounts"] {
        let dir = TestDir::new("meta-local-drives");
        let good = dir.file("one.txt", "one\n");
        let usb1 = Path::new(container).join("usb1");
        let usb2 = Path::new(container).join("usb2");
        let body = if container == "/test-mounts" {
            Arc::<str>::from(format!(
                "{LOCAL}2 1 8:2 / {} rw - ext4 /dev/b rw\n3 1 8:3 / {} rw - ext4 /dev/c rw\n",
                usb1.display(),
                usb2.display()
            ))
        } else {
            LOCAL.into()
        };
        let stuck = resolve::local_key(&usb1, &body);
        let sibling = resolve::local_key(&usb2, &body);
        assert!(matches!(&stuck, ProbeKey::Local(path) if path == &usb1));
        assert!(matches!(&sibling, ProbeKey::Local(path) if path == &usb2));
        let (entered, parked) = mpsc::channel();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Arc::new(Mutex::new(blocked));
        let (tx, rx) = mpsc::channel();
        let local = Box::new(move |(job, key): Probe| {
            let token = job.token;
            let good = good.clone();
            let entered = entered.clone();
            let blocked = blocked.clone();
            job.run_with(key, DEADLINE, move |_, text, media, archive| {
                if token == 1 {
                    entered.send(()).unwrap();
                    let _ = blocked.lock().unwrap().recv_timeout(WAIT);
                }
                read(&good, text, media, archive)
            });
        });
        let mut workers = workers(Fixtures {
            mountinfo: Box::new(move || Ok(body.clone())),
            local_read: Some(local),
            read_link: Arc::new(|_| Err(io::Error::from(io::ErrorKind::InvalidInput))),
            ..Fixtures::live()
        });
        workers.submit(None, job(&usb1, 1, &tx));
        parked.recv_timeout(WAIT).unwrap();
        expect_failed(&rx, 1);
        assert!(stuck.is_stuck());
        assert!(!sibling.is_stuck());
        workers.submit(None, job(&usb2, 2, &tx));
        expect_ok(&rx, 2);
        drop(release);
    }
}

#[test]
fn routing_reads_real_mountinfo_for_a_live_local_file() {
    let dir = TestDir::new("meta-real-mountinfo");
    let (tx, rx) = mpsc::channel();
    let mut workers = workers(Fixtures::live());
    workers.submit(None, job(&dir.file("one.txt", "one\n"), 1, &tx));
    expect_ok(&rx, 1);
}

#[test]
fn routing_mountinfo_error_replies_once_without_a_probe() {
    let dir = TestDir::new("meta-mountinfo-error");
    let (tx, rx) = mpsc::channel();
    let caller = std::thread::current().id();
    let calls = Arc::new(AtomicUsize::new(0));
    let links = calls.clone();
    let reads = calls.clone();
    let local = fixture_read(DEADLINE, move |_, _| {
        reads.fetch_add(1, Ordering::Relaxed);
    });
    let mut workers = workers(Fixtures {
        mountinfo: Box::new(move || {
            assert_ne!(std::thread::current().id(), caller);
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        }),
        read_link: Arc::new(move |_| {
            links.fetch_add(1, Ordering::Relaxed);
            Err(io::Error::from(io::ErrorKind::InvalidInput))
        }),
        local_read: Some(local),
        ..Fixtures::live()
    });
    workers.submit(None, job(&dir.file("one.txt", "one\n"), 1, &tx));
    expect_failed(&rx, 1);
    drop(tx);
    assert!(matches!(
        rx.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn cursor_moves_coalesce_before_mountinfo_or_link_probes() {
    let dir = TestDir::new("meta-routing-slots");
    let path = dir.file("one.txt", "one\n");
    let (tx, rx) = mpsc::channel();
    let (entered, parked) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let mut workers = workers(Fixtures {
        mountinfo: Box::new(move || {
            if observed.fetch_add(1, Ordering::Relaxed) == 0 {
                entered.send(()).unwrap();
                blocked.recv_timeout(WAIT).unwrap();
            }
            Ok(LOCAL.into())
        }),
        ..Fixtures::live()
    });
    workers.submit(None, job(&path, 1, &tx));
    parked.recv_timeout(WAIT).unwrap();
    workers.submit(Some("columns"), job(&path, 2, &tx));
    workers.submit(Some("columns"), job(&path, 3, &tx));
    expect_failed(&rx, 2);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    release.send(()).unwrap();
    expect_ok(&rx, 1);
    expect_ok(&rx, 3);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[test]
fn a_readable_ninth_symlink_keeps_the_bounded_metadata_read() {
    let dir = TestDir::new("meta-nine-links");
    dir.file("target.txt", "one\n");
    symlink("target.txt", dir.join("link9")).unwrap();
    for hop in 1..9 {
        symlink(format!("link{}", hop + 1), dir.join(&format!("link{hop}"))).unwrap();
    }
    let (tx, rx) = mpsc::channel();
    let mut workers = workers(Fixtures::live());
    workers.submit(None, job(&dir.join("link1"), 1, &tx));
    expect_ok(&rx, 1);
}

#[test]
fn an_older_symlink_cannot_supersede_a_newer_remote_request() {
    let dir = TestDir::new("meta-remote-slot-order");
    let mount = dir.dir("remote");
    let direct = dir.file("remote/file.txt", "one\n");
    let link = dir.join("link");
    symlink(&direct, &link).unwrap();
    let body = Arc::<str>::from(remote_mount(&mount));
    let (entered, parked) = mpsc::channel();
    let (release, resume) = mpsc::channel::<()>();
    let resume = Mutex::new(resume);
    let (tx, rx) = mpsc::channel();
    let old = link.clone();
    let mut workers = workers(Fixtures {
        mountinfo: Box::new(move || Ok(body.clone())),
        read_link: Arc::new(move |path| {
            if path == old {
                entered.send(()).unwrap();
                resume.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
            std::fs::read_link(path)
        }),
        ..Fixtures::live()
    });
    workers.submit(Some("columns"), job(&link, 1, &tx));
    parked.recv_timeout(WAIT).unwrap();
    workers.submit(Some("columns"), job(&direct, 2, &tx));
    expect_ok(&rx, 2);
    release.send(()).unwrap();
    expect_failed(&rx, 1);
}

#[test]
fn local_key_is_purely_lexical_and_performs_no_read_link() {
    let dir = TestDir::new("meta-local-key-lexical");
    let target = dir.dir("target");
    let link = dir.join("link");
    symlink(&target, &link).unwrap();
    let body = format!("{LOCAL}2 1 0:40 / {} rw - ext4 /dev/sdb1 rw\n", target.display());
    crate::backend::mountinfo::test_reset_link_reads();
    let key = resolve::local_key(&link, &body);
    assert!(
        crate::backend::mountinfo::test_link_reads().is_empty(),
        "local_key must never issue std::fs::read_link on the routing thread: {:?}",
        crate::backend::mountinfo::test_link_reads()
    );
    assert!(key == ProbeKey::Local(dir.path().to_path_buf()));
}
