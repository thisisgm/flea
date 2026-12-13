use super::*;

fn nine_links(dir: &TestDir, target: &Path) -> PathBuf {
    for hop in 1..9 {
        symlink(format!("link{}", hop + 1), dir.join(&format!("link{hop}"))).unwrap();
    }
    symlink(target, dir.join("link9")).unwrap();
    dir.join("link1")
}

#[test]
fn ninth_link_routes_absolute_and_relative_targets_to_the_remote_lane() {
    for relative in [false, true] {
        let root = TestDir::new("meta-ninth-remote");
        let rows = TestDir::new("meta-ninth-rows");
        let mount = root.dir("remote");
        let file = root.file("remote/file.txt", "one\n");
        let target = if relative {
            Path::new("..")
                .join(root.path().file_name().unwrap())
                .join("remote")
        } else {
            mount.clone()
        };
        let link = nine_links(&rows, &target).join("file.txt");
        let sibling = rows.file("healthy.txt", "one\n");
        let body = Arc::<str>::from(remote_mount(&mount));
        let (entered, parked) = mpsc::channel();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Mutex::new(blocked);
        let expected = link.clone();
        let remote = fixture_read(iomount::CALL_DEADLINE, move |_, path| {
            assert_eq!(path, expected);
            entered.send(()).unwrap();
            let _ = blocked.lock().unwrap().recv_timeout(2 * WAIT);
        });
        let mut workers = workers(Fixtures {
            remote: Some(Worker::start(QUEUE, remote)),
            mountinfo: Box::new(move || Ok(body.clone())),
            ..Fixtures::live()
        });
        let (tx, rx) = mpsc::channel();
        let (good_tx, good_rx) = mpsc::channel();
        let key = ProbeKey::Mount(mount.clone());
        workers.submit(None, job(&link, 1, &tx));
        parked.recv_timeout(WAIT).unwrap();
        assert_eq!(active_count(&key), Some(1));
        workers.submit(None, job(&sibling, 2, &good_tx));
        expect_ok(&good_rx, 2);
        assert!(rx.try_recv().is_err());
        expect_failed(&rx, 1);
        assert!(key.is_stuck());
        assert!(!ProbeKey::Local(rows.path().to_owned()).is_stuck());
        workers.submit(None, job(&sibling, 3, &good_tx));
        expect_ok(&good_rx, 3);
        workers.submit(None, job(&file, 4, &tx));
        expect_failed(&rx, 4);
        iomount::clear_stuck(&mount);
        drop(release);
    }
}

#[test]
fn tenth_link_timeout_does_not_mark_local_siblings_stuck() {
    let dir = TestDir::new("meta-tenth-local");
    symlink("healthy.txt", dir.join("link10")).unwrap();
    assert_isolated_timeout(&dir, Path::new("link10"), dir.join("link10"));
}

#[test]
fn ninth_link_target_with_dotdot_does_not_mark_its_parent_stuck() {
    let dir = TestDir::new("meta-ninth-dotdot");
    symlink(dir.dir("subdir"), dir.join("link10")).unwrap();
    assert_isolated_timeout(&dir, Path::new("link10/.."), dir.path().to_owned());
}

fn assert_isolated_timeout(dir: &TestDir, target: &Path, resolved: PathBuf) {
    let sibling = dir.file("healthy.txt", "one\n");
    let link = nine_links(dir, target);
    let (entered, parked) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let local = fixture_read(DEADLINE, move |token, _| {
        if token == 1 {
            entered.send(()).unwrap();
            let _ = blocked.lock().unwrap().recv_timeout(2 * WAIT);
        }
    });
    let mut workers = lanes(Some(local), None);
    let (tx, rx) = mpsc::channel();
    let key = ProbeKey::Isolated(resolved);
    workers.submit(None, job(&link, 1, &tx));
    parked.recv_timeout(WAIT).unwrap();
    assert_eq!(active_count(&key), Some(1));
    workers.submit(None, job(&sibling, 2, &tx));
    expect_failed(&rx, 1);
    assert!(key.is_stuck());
    assert!(!ProbeKey::Local(dir.path().to_owned()).is_stuck());
    expect_ok(&rx, 2);
    workers.submit(None, job(&sibling, 3, &tx));
    expect_ok(&rx, 3);
    assert_eq!(active_count(&key), Some(1));
    drop(release);
}
