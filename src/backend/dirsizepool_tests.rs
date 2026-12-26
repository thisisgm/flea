use super::super::Worker;
use super::*;
use std::collections::BTreeSet;

const WAIT: Duration = Duration::from_secs(5);

struct Rig {
    worker: Worker,
    replies: Receiver<Event>,
    entered: Receiver<PathBuf>,
    held: HashMap<PathBuf, Sender<()>>,
    _mounts: crate::backend::iomount::BodyGuard,
}

impl Rig {
    fn new(threads: usize, fstype: &str, paths: &[&str]) -> Self {
        let (events, replies) = events::channel();
        let (entered, entry) = channel();
        let mut held = HashMap::new();
        let mut blocks = HashMap::new();
        for &path in paths {
            let (release, blocked) = channel();
            held.insert(PathBuf::from(path), release);
            blocks.insert(PathBuf::from(path), Mutex::new(blocked));
        }
        let walk = Arc::new(
            move |path: &Path, _seed: Option<Pins>, stopped: &(dyn Fn() -> bool + Sync)| {
            if let Some(blocked) = blocks.get(path) {
                entered.send(path.to_path_buf()).unwrap();
                let _ = blocked.lock().unwrap().recv_timeout(WAIT);
            }
            (
                dirsize::DirSize {
                    bytes: 42,
                    partial: stopped(),
                },
                Pins::default(),
            )
        });
        let worker = Worker::with_pool(events, Some(threads), walk);
        let mounts = format!(
            "1 0 0:1 / / rw - tmpfs tmpfs rw\n\
             2 1 0:2 / /a rw - {fstype} fixture rw\n\
             3 1 0:3 / /b rw - {fstype} fixture rw\n"
        );
        Self {
            worker,
            replies,
            entered: entry,
            held,
            _mounts: crate::backend::iomount::test_hold_body(mounts),
        }
    }

    fn submit(&mut self, rows: &[(usize, &str)]) {
        self.worker
            .start(rows.iter().map(|&(row, path)| (row, path.into())).collect());
    }

    fn age(&self, row: usize, elapsed: Duration) {
        let id = self.worker.pending[&(row, crate::backend::proto::dircount::DirSizeMode::Size)].id;
        *self
            .worker
            .pool
            .started
            .lock()
            .unwrap()
            .get_mut(&id)
            .unwrap() = Instant::now() - elapsed;
    }

    fn age_marks(&mut self) {
        for mark in self.worker.stuck.values_mut() {
            mark.since = Instant::now() - Duration::from_secs(61);
        }
        self.worker.prune_stuck();
    }

    fn release(&mut self, path: &str) {
        self.held.remove(Path::new(path)).unwrap().send(()).unwrap();
    }

    fn next(&mut self) -> (Done, bool) {
        loop {
            let Event::DirSize(done) = self.replies.recv_timeout(WAIT).unwrap() else {
                panic!("expected a size reply");
            };
            let accepted = self.worker.accept(&done);
            if done.is_wake() {
                continue;
            }
            return (done, accepted);
        }
    }
}

#[test]
fn dirsize_retiring_one_row_preserves_a_held_sibling_and_new_work() {
    let mut rig = Rig::new(2, "fuseblk", &["/a/held", "/b/held"]);
    rig.submit(&[(0, "/a/held")]);
    assert_eq!(
        rig.entered.recv_timeout(WAIT).unwrap(),
        Path::new("/a/held")
    );
    rig.submit(&[(1, "/b/held")]);
    assert_eq!(
        rig.entered.recv_timeout(WAIT).unwrap(),
        Path::new("/b/held")
    );
    rig.age(0, Duration::from_millis(3001));
    rig.worker.cancel_rows(&[0]);
    rig.submit(&[(2, "/fresh")]);
    rig.release("/b/held");
    rig.release("/a/held");

    let mut published = BTreeSet::new();
    for _ in 0..4 {
        let (done, accepted) = rig.next();
        if accepted {
            assert!(!done.result.partial);
            assert_eq!(done.result.bytes, 42);
            assert!(published.insert(done.row));
        } else {
            assert_eq!(done.row, 0);
        }
    }
    assert_eq!(published, BTreeSet::from([1, 2]));
    while let Ok(Event::DirSize(done)) = rig.replies.try_recv() {
        assert!(
            done.is_wake(),
            "unexpected non-wake reply on row {}",
            done.row
        );
    }
}

#[test]
fn dirsize_retired_mounts_recover_independently_after_their_own_last_walk() {
    check_recovery(false);
    check_recovery(true);
}

fn check_recovery(two_on_b: bool) {
    let mut rig = Rig::new(4, "tmpfs", &["/a/one", "/b/one", "/b/two"]);
    let rows = [(0, "/a/one"), (1, "/b/one"), (2, "/b/two")];
    let count = if two_on_b { 3 } else { 2 };
    rig.submit(&rows[..count]);
    for _ in 0..count {
        rig.entered.recv_timeout(WAIT).unwrap();
    }
    for row in 0..count {
        rig.age(row, Duration::from_millis(3001));
    }
    rig.submit(&[]);
    for _ in 0..count {
        let (done, accepted) = rig.next();
        assert!(accepted && done.result.partial && done.result.bytes == 0);
    }

    rig.release("/b/one");
    let (late, accepted) = rig.next();
    assert_eq!(late.row, 1);
    assert!(!accepted);
    rig.age_marks();
    assert_eq!(rig.worker.stuck[Path::new("/a")].walks, 1);
    if two_on_b {
        assert_eq!(rig.worker.stuck[Path::new("/b")].walks, 1);
        rig.release("/b/two");
        let (late, accepted) = rig.next();
        assert_eq!(late.row, 2);
        assert!(!accepted);
        rig.age_marks();
    }
    assert!(rig.worker.stuck.contains_key(Path::new("/a")));
    assert!(!rig.worker.stuck.contains_key(Path::new("/b")));
    rig.submit(&[(3, "/a/fresh"), (4, "/b/fresh")]);
    for _ in 0..2 {
        let (done, accepted) = rig.next();
        assert!(accepted);
        assert_eq!(done.result.partial, done.row == 3);
        assert_eq!(done.result.bytes, if done.row == 3 { 0 } else { 42 });
    }
}

#[test]
fn dirsize_two_hung_mounts_leave_room_for_a_third_mount() {
    for (kind, limit) in [("fuseblk", 1), ("tmpfs", 4)] {
        let paths: Vec<_> = ["/a", "/b"]
            .into_iter()
            .flat_map(|mount| (0..10).map(move |row| format!("{mount}/{row}")))
            .collect();
        let paths: Vec<_> = paths.iter().map(String::as_str).collect();
        let mut rig = Rig::new(8, kind, &paths);
        for group in 0..2 {
            let rows = (group * 10..group * 10 + 10)
                .map(|row| (row, paths[row]))
                .collect::<Vec<_>>();
            rig.submit(&rows);
            for _ in 0..limit {
                rig.entered.recv_timeout(WAIT).unwrap();
            }
            assert_eq!(rig.worker.running.len(), limit);
            if group == 1 {
                rig.submit(&[(20, "/healthy-before-retirement")]);
                let (done, accepted) = rig.next();
                assert!(accepted && !done.result.partial);
                assert_eq!(done.row, 20);
                assert_eq!(done.result.bytes, 42);
            }
            for (row, _) in rows.iter().take(limit) {
                rig.age(*row, Duration::from_millis(3001));
            }
            rig.submit(&[]);
            for _ in 0..10 {
                let (done, accepted) = rig.next();
                assert!(accepted && done.result.partial && done.result.bytes == 0);
            }
            assert_eq!(rig.worker.abandoned.len(), (group + 1) * limit);
        }
        rig.submit(&[(21, "/healthy-after-retirement")]);
        let (done, accepted) = rig.next();
        assert!(accepted && !done.result.partial);
        assert_eq!(done.row, 21);
        assert_eq!(done.result.bytes, 42);
    }
}

#[test]
fn dirsize_cancelled_listing_stays_cancelled_through_retirement() {
    let mut rig = Rig::new(1, "fuseblk", &["/a/held"]);
    rig.submit(&[(0, "/a/held"), (1, "/old-queued")]);
    rig.entered.recv_timeout(WAIT).unwrap();
    rig.worker.cancel();
    rig.age(0, Duration::from_millis(2100));
    rig.submit(&[]);
    assert!(rig.worker.stuck.is_empty());
    rig.age(0, Duration::from_millis(3001));
    rig.submit(&[(0, "/fresh")]);
    rig.release("/a/held");
    let mut published = Vec::new();
    for _ in 0..4 {
        let (done, accepted) = rig.next();
        if accepted {
            assert!(!done.result.partial);
            published.push(done.row);
        }
    }
    assert_eq!(published, [0]);
}

#[test]
fn dirsize_blocked_walk_and_siblings_finish_on_deadline_without_submit() {
    let mut rig = Rig::new(2, "fuseblk", &["/a/held"]);
    rig.worker.stuck_after = Duration::from_millis(40);
    rig.submit(&[(0, "/a/held"), (1, "/a/sibling-1"), (2, "/a/sibling-2")]);
    rig.entered.recv_timeout(WAIT).unwrap();
    // Never call submit(&[]): the pool watchdog must wake accept() and finish all three rows.
    let mut finished = BTreeSet::new();
    while finished.len() < 3 {
        let (done, accepted) = rig.next();
        if accepted {
            assert!(done.result.partial && done.result.bytes == 0);
            assert!(finished.insert(done.row));
        }
    }
    assert_eq!(finished, BTreeSet::from([0, 1, 2]));
    rig.release("/a/held");
}
