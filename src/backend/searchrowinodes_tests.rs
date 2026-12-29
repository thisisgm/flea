use super::*;
use crate::backend::inotifyburst::{EVENT_HEADER, event};
use crate::backend::searchrowcache::ROW_CAP;
use crate::backend::searchrowcache::test_support::{Fixture, FOREIGN_WD};
use crate::backend::watch::{IN_ATTRIB, IN_MODIFY};
use std::sync::atomic::Ordering;

#[test]
fn search_fs3ra_inode_own_ignored_is_consumed_without_invalidation() {
    let root = Fixture::new();
    root.file("a", "a");
    root.file("b", "b");
    let mut inodes = Inodes::default();
    let all = HashSet::from([root.join("a"), root.join("b")]);
    inodes.cover(&all);
    assert!(inodes.cover(&all));
    assert!(inodes.cover(&HashSet::from([root.join("b")])));
    assert!(inodes.retired.is_empty(), "the handoff drain consumes our IN_IGNORED");
    assert_eq!(inodes.len(), 1);
    assert_eq!(inodes.counts.opens.load(Ordering::Relaxed), 1);
    assert_eq!(inodes.counts.removes.load(Ordering::Relaxed), 1);
    assert_eq!(inodes.counts.closes_inline.load(Ordering::Relaxed), 0);
}

#[test]
fn search_fs3ra_inode_foreign_lost_self_and_write_events_remove_all_coverage() {
    let root = Fixture::new();
    root.file("a", "a");
    root.file("b", "b");
    for mask in [IN_IGNORED, IN_Q_OVERFLOW, IN_MOVE_SELF, IN_DELETE_SELF, IN_UNMOUNT, IN_MODIFY] {
        let mut inodes = Inodes::default();
        let all = HashSet::from([root.join("a"), root.join("b")]);
        inodes.cover(&all);
        assert!(!inodes.burst(&event(FOREIGN_WD, mask, b"")), "mask {mask:x}");
        inodes.assert_cleared();
        assert!(inodes.fd.is_some());
        assert_eq!(inodes.counts.closes_inline.load(Ordering::Relaxed), 0);
        inodes.cover(&all);
        assert!(inodes.covered(&root.join("a")) && inodes.covered(&root.join("b")));
        assert_eq!(inodes.counts.opens.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn search_fs3ra_inode_truncated_events_fail_closed_on_the_same_descriptor() {
    let root = Fixture::new();
    root.file("row", "row");
    for bytes in [vec![0u8; EVENT_HEADER - 1], event(FOREIGN_WD, IN_MODIFY, b"name")[..EVENT_HEADER + 1].to_vec()] {
        let mut inodes = Inodes::default();
        inodes.cover(&HashSet::from([root.join("row")]));
        assert!(!inodes.burst(&bytes));
        inodes.assert_cleared();
        assert!(inodes.fd.is_some());
    }
}

// Arm between reads without cover's quiescence check, which would drain the pending acknowledgments.
fn arm_before_next_read(inodes: &mut Inodes, path: &Path) {
    let fd = inodes.fd.as_ref().unwrap().as_raw_fd();
    let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    let wd = unsafe { inotify_add_watch(fd, name.as_ptr(), MASK) };
    assert!(wd >= 0, "{}", std::io::Error::last_os_error());
    assert!(inodes.refs.insert(wd, 1).is_none());
    assert!(inodes.paths.insert(path.to_owned(), wd).is_none());
}

// Alternate distinct events until one lost read leaves exactly a full drain, plus the live row's acknowledgment.
fn fill_queue_past_one_drain(inodes: &Inodes, live: &Path) {
    let fd = inodes.fd.as_ref().unwrap().as_raw_fd();
    let mut file = std::fs::File::options().append(true).open(live).unwrap();
    let permissions = file.metadata().unwrap().permissions();
    loop {
        let mut queued: c_int = 0;
        assert_eq!(unsafe { libc::ioctl(fd, libc::FIONREAD, &mut queued) }, 0);
        if queued as usize >= (DRAIN_READ_LIMIT + 1) * READ_BUFFER_BYTES { return; }
        if (queued as usize / EVENT_HEADER).is_multiple_of(2) {
            file.set_permissions(permissions.clone()).unwrap();
        } else {
            std::io::Write::write_all(&mut file, b"x").unwrap();
        }
    }
}

// Delete all but one watched row each round, so every loss retires watches the kernel already removed.
fn assert_repeated_loss_bounds_retired(exhaust: bool) {
    const ROUNDS: usize = 8;
    let root = Fixture::new();
    let mut inodes = Inodes::default();
    let live = root.join("live");
    let doomed: Vec<_> = (0..100).map(|i| root.join(&format!("row-{i}"))).collect();
    let paths: HashSet<_> = doomed.iter().chain([&live]).cloned().collect();
    for round in 0..ROUNDS {
        for path in &paths { std::fs::write(path, "row").unwrap(); }
        if exhaust && round > 0 {
            assert!(matches!(inodes.unchanged_change(), Change::Lost), "the queue must outlast one drain");
        }
        if inodes.fd.is_none() {
            inodes.cover(&paths);
        } else {
            for path in &paths { arm_before_next_read(&mut inodes, path); }
        }
        assert_eq!(inodes.len(), paths.len());
        for path in &doomed { std::fs::remove_file(path).unwrap(); }
        if exhaust { fill_queue_past_one_drain(&inodes, &live); }
        assert!(matches!(inodes.unchanged_change(), Change::Lost));
        inodes.assert_cleared();
        assert!(
            inodes.retired.len() <= ROW_CAP && inodes.retired.capacity() <= 2 * ROW_CAP,
            "round {round}: {} retired entries, capacity {}", inodes.retired.len(), inodes.retired.capacity()
        );
    }
    assert_eq!(inodes.retired.len(), 1, "only the live row's acknowledgment is still queued");
    if exhaust {
        assert!(matches!(inodes.unchanged_change(), Change::Lost));
        assert!(inodes.fd.is_none(), "an exhausted drain discards its descriptor");
    } else {
        assert!(matches!(inodes.unchanged_change(), Change::Clean));
    }
    assert_eq!(inodes.retired.capacity(), 0);

    let row = root.join("recovered");
    root.file("recovered", "row");
    std::fs::hard_link(&row, root.join("alias")).unwrap();
    let rows = HashSet::from([row.clone()]);
    inodes.cover(&rows);
    assert!(inodes.cover(&rows));
    root.file("alias", "written through its hard link");
    assert!(matches!(inodes.unchanged_change(), Change::Dirty(paths) if paths.contains(&row)));
    assert_eq!(inodes.counts.opens.load(Ordering::Relaxed), if exhaust { ROUNDS + 1 } else { 1 });
    assert_eq!(inodes.counts.closes_inline.load(Ordering::Relaxed), 0);
}

#[test]
fn search_fs3ra_repeated_inode_loss_bounds_retired_before_quiescence() {
    assert_repeated_loss_bounds_retired(false);
}

#[test]
fn search_fs3ra_repeated_exhausted_inode_drains_bound_retired_before_quiescence() {
    assert_repeated_loss_bounds_retired(true);
}

#[test]
fn search_fs3ra_inode_retired_limit_discards_live_coverage_and_allocation() {
    let root = Fixture::new();
    let row = root.join("row");
    let other = root.join("other");
    root.file("row", "row");
    root.file("other", "other");
    let mut inodes = Inodes::default();
    inodes.cover(&HashSet::from([row.clone()]));
    for _ in 1..ROW_CAP {
        inodes.clear();
        arm_before_next_read(&mut inodes, &row);
    }
    inodes.clear();
    assert_eq!(inodes.retired.len(), ROW_CAP);

    arm_before_next_read(&mut inodes, &row);
    arm_before_next_read(&mut inodes, &other);
    inodes.invalidate(&row);
    inodes.assert_cleared();
    assert!(inodes.fd.is_none());
    assert_eq!(inodes.retired.capacity(), 0);
}

#[test]
fn search_fs3ra_inode_split_delete_and_ignored_keep_replacement_armed() {
    let root = Fixture::new();
    let row = root.join("row");
    root.file("row", "old");
    let mut inodes = Inodes::default();
    let paths = HashSet::from([row.clone()]);
    inodes.cover(&paths);
    assert!(inodes.cover(&paths));
    let fd = inodes.fd.as_ref().unwrap().as_raw_fd();
    let old = inodes.paths[&row];
    std::fs::remove_file(&row).unwrap();

    let mut first = [0; 2 * EVENT_HEADER];
    let count = unsafe { read(fd, first.as_mut_ptr().cast(), first.len()) };
    assert_eq!(count, first.len() as isize);
    assert_eq!(first.as_slice(), [event(old, IN_ATTRIB, b""), event(old, IN_DELETE_SELF, b"")].concat());
    assert!(matches!(inodes.burst_change(&first), Change::Lost));
    assert!(inodes.retired.contains(&old), "EINVAL still leaves IN_IGNORED pending");

    root.file("row", "replacement");
    arm_before_next_read(&mut inodes, &row);
    assert!(inodes.cover(&paths), "the old IN_IGNORED must leave the replacement covered");
    assert!(inodes.retired.is_empty());
    assert!(inodes.watches_inode(&row));
    assert_eq!(inodes.counts.opens.load(Ordering::Relaxed), 1);
}
