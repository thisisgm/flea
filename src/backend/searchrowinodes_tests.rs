use super::*;
use crate::backend::inotifyburst::{EVENT_HEADER, event};
use crate::backend::searchrowcache::ROW_CAP;
use crate::backend::searchrowcache::test_support::{Fixture, FOREIGN_WD};
use crate::backend::watch::{IN_ATTRIB, IN_MODIFY};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{FileExt, symlink};
use std::sync::atomic::Ordering;

const LOSS_ROUNDS: usize = 8;
// One lost read, then a drain that uses every read it is allowed.
const PAST_ONE_DRAIN_BYTES: usize = (DRAIN_READ_LIMIT + 1) * READ_BUFFER_BYTES;
// Two steps queue at least one event until the queue is full, so this always reaches PAST_ONE_DRAIN_BYTES.
const FILL_STEP_LIMIT: usize = 20_000;

fn requested<const N: usize>(paths: [PathBuf; N]) -> collections::HashSet<PathBuf, PathState> {
    paths.into_iter().collect()
}

#[test]
fn inode_drain_returns_each_hard_link_path_once_across_reads() {
    let (reader, writer) = std::os::unix::net::UnixDatagram::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    let mut inodes = Inodes::default();
    // Two inode descriptors, each with two armed names. Each datagram takes a separate read.
    for (path, wd) in [("a", 1), ("a-link", 1), ("b", 2), ("b-link", 2)] {
        inodes.paths.insert(path.into(), wd);
        *inodes.refs.entry(wd).or_default() += 1;
    }
    inodes.fd = Some(reader.into());
    let burst = [event(1, IN_MODIFY, b""), event(2, IN_MODIFY, b"")].concat().repeat(32);
    writer.send(&burst).unwrap();
    writer.send(&burst).unwrap();

    let Change::Dirty(mut dirty) = inodes.unchanged_change() else {
        panic!("the armed inodes must be dirty");
    };
    assert_eq!(dirty.len(), inodes.paths.len());
    dirty.sort_unstable();
    assert_eq!(dirty, ["a", "a-link", "b", "b-link"].map(PathBuf::from));
}

#[test]
fn search_fs3ra_inode_own_ignored_is_consumed_without_invalidation() {
    let root = Fixture::new();
    let a = root.isolated_file("a", "a");
    let b = root.isolated_file("b", "b");
    let mut inodes = Inodes::default();
    let all = requested([a, b.clone()]);
    inodes.cover(&all);
    assert!(inodes.cover(&all));
    assert!(inodes.cover(&requested([b])));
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
        let all = requested([root.join("a"), root.join("b")]);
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
        inodes.cover(&requested([root.join("row")]));
        assert!(!inodes.burst(&bytes));
        inodes.assert_cleared();
        assert!(inodes.fd.is_some());
    }
}

// Arm between reads without cover's quiescence check, which would drain the pending acknowledgments.
fn arm_before_next_read(inodes: &mut Inodes, path: &Path) {
    let fd = inodes.fd.as_ref().unwrap().as_raw_fd();
    let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: fd is a live inotify descriptor and name is NUL-terminated and valid for the call.
    let wd = unsafe { inotify_add_watch(fd, name.as_ptr(), MASK) };
    assert!(wd >= 0, "{}", std::io::Error::last_os_error());
    assert!(inodes.refs.insert(wd, 1).is_none());
    assert!(inodes.paths.insert(path.to_owned(), wd).is_none());
}

// Queue more than PAST_ONE_DRAIN_BYTES, or answer false once the kernel's queue limit drops events first.
fn fill_queue_past_one_drain(inodes: &Inodes, live: &Path) -> bool {
    let fd = inodes.fd.as_ref().unwrap().as_raw_fd();
    let mut file = File::options().append(true).open(live).unwrap();
    let permissions = file.metadata().unwrap().permissions();
    let (mut last, mut stalled) = (0, 0);
    for step in 0..FILL_STEP_LIMIT {
        let mut queued: c_int = 0;
        // SAFETY: fd stays live and FIONREAD writes one c_int to queued.
        assert_eq!(unsafe { libc::ioctl(fd, libc::FIONREAD, &mut queued) }, 0);
        if queued as usize > PAST_ONE_DRAIN_BYTES { return true; }
        // One step can merge into an equal last event; two in a row mean the queue is full.
        stalled = if queued == last { stalled + 1 } else { 0 };
        if stalled == 2 { return false; }
        last = queued;
        if step.is_multiple_of(2) {
            file.set_permissions(permissions.clone()).unwrap();
        } else {
            file.write_all(b"x").unwrap();
        }
    }
    false
}

fn assert_retired_bounded(inodes: &Inodes, round: usize) {
    assert!(
        inodes.retired.len() <= ROW_CAP && inodes.retired.capacity() <= 2 * ROW_CAP,
        "round {round}: {} retired entries, capacity {}", inodes.retired.len(), inodes.retired.capacity()
    );
}

fn assert_recovers(inodes: &mut Inodes, root: &Fixture) {
    let row = root.isolated_file("recovered", "row");
    std::fs::hard_link(&row, root.join("alias")).unwrap();
    let rows = requested([row.clone()]);
    inodes.cover(&rows);
    assert!(inodes.cover(&rows));
    root.file("alias", "written through its hard link");
    assert!(matches!(inodes.unchanged_change(), Change::Dirty(paths) if paths.contains(&row)));
    assert_eq!(inodes.counts.closes_inline.load(Ordering::Relaxed), 0);
}

// Delete all but one watched row each round, so every loss retires watches the kernel already removed.
fn assert_repeated_loss_bounds_retired(exhaust: bool) {
    let root = Fixture::new();
    let mut inodes = Inodes::default();
    let live = root.join("live");
    let doomed: Vec<_> = (0..100).map(|i| root.join(&format!("row-{i}"))).collect();
    let paths: collections::HashSet<_, PathState> = doomed.iter().chain([&live]).cloned().collect();
    for round in 0..LOSS_ROUNDS {
        std::fs::write(&live, "row").unwrap();
        // A symlink never has a writer, so no sibling fork's inherited descriptor can delay its deletion events.
        for path in &doomed { symlink("live", path).unwrap(); }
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
        let outlasts = !exhaust || fill_queue_past_one_drain(&inodes, &live);
        assert!(matches!(inodes.unchanged_change(), Change::Lost));
        inodes.assert_cleared();
        assert_retired_bounded(&inodes, round);
        // This kernel's queue is shorter than one drain, so only the replayed test below can exhaust it.
        if !outlasts { return assert_recovers(&mut inodes, &root); }
    }
    assert_eq!(inodes.retired.len(), 1, "only the live row's acknowledgment is still queued");
    if exhaust {
        assert!(matches!(inodes.unchanged_change(), Change::Lost));
        assert!(inodes.fd.is_none(), "an exhausted drain discards its descriptor");
    } else {
        assert!(matches!(inodes.unchanged_change(), Change::Clean));
    }
    assert_eq!(inodes.retired.capacity(), 0);

    assert_recovers(&mut inodes, &root);
    assert_eq!(inodes.counts.opens.load(Ordering::Relaxed), if exhaust { LOSS_ROUNDS + 1 } else { 1 });
}

#[test]
fn search_fs3ra_repeated_inode_loss_bounds_retired_before_quiescence() {
    assert_repeated_loss_bounds_retired(false);
}

#[test]
fn search_fs3ra_repeated_exhausted_inode_drains_bound_retired_before_quiescence() {
    assert_repeated_loss_bounds_retired(true);
}

// Replay the exhausting schedule from a file, so it does not depend on the kernel's queue limit.
#[test]
fn search_fs3ra_replayed_exhausted_inode_drains_bound_retired_before_quiescence() {
    let root = Fixture::new();
    let mut inodes = Inodes::default();
    let mut queue = File::options().read(true).write(true).create_new(true).open(root.join("queue")).unwrap();
    let mut end = 0;
    for round in 0..LOSS_ROUNDS {
        if inodes.fd.is_none() {
            // A new descriptor starts with an empty queue. The clone shares this read position.
            queue.seek(SeekFrom::Start(end)).unwrap();
            inodes.fd = Some(queue.try_clone().unwrap().into());
        }
        let first = round as i32 * 101 + 1;
        let live = first + 100;
        let mut events = Vec::new();
        for wd in first..=live {
            inodes.refs.insert(wd, 1);
            inodes.paths.insert(root.join(&wd.to_string()), wd);
            if wd == live { break; }
            for mask in [IN_ATTRIB, IN_DELETE_SELF, IN_IGNORED] { events.extend(event(wd, mask, b"")); }
        }
        while events.len() < PAST_ONE_DRAIN_BYTES { events.extend(event(live, IN_MODIFY, b"")); }
        events.extend(event(live, IN_IGNORED, b""));
        queue.write_all_at(&events, end).unwrap();
        end += events.len() as u64;

        // inotify_rm_watch answers EINVAL for a file, as it does for a watch the kernel already removed.
        assert!(matches!(inodes.unchanged_change(), Change::Lost));
        inodes.assert_cleared();
        assert!(matches!(inodes.unchanged_change(), Change::Lost));
        assert_retired_bounded(&inodes, round);
    }
    assert!(inodes.fd.is_none(), "an exhausted drain discards its descriptor");
    assert_eq!(inodes.retired.capacity(), 0);
    assert_eq!(queue.stream_position().unwrap(), end - EVENT_HEADER as u64, "every drain stops at its read limit");
    assert_recovers(&mut inodes, &root);
}

#[test]
fn search_fs3ra_inode_retired_limit_discards_live_coverage_and_allocation() {
    let root = Fixture::new();
    let row = root.join("row");
    let other = root.join("other");
    root.file("row", "row");
    root.file("other", "other");
    let mut inodes = Inodes::default();
    inodes.cover(&requested([row.clone()]));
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
    // Isolated writers: a writable descriptor inherited by a sibling fork would hold back the deletion events.
    let row = root.isolated_file("row", "old");
    let mut inodes = Inodes::default();
    let paths = requested([row.clone()]);
    inodes.cover(&paths);
    assert!(inodes.cover(&paths));
    let fd = inodes.fd.as_ref().unwrap().as_raw_fd();
    let old = inodes.paths[&row];
    std::fs::remove_file(&row).unwrap();

    let mut first = [0; 2 * EVENT_HEADER];
    // SAFETY: fd stays live and first has first.len() writable bytes.
    let count = unsafe { read(fd, first.as_mut_ptr().cast(), first.len()) };
    assert_eq!(count, first.len() as isize);
    assert_eq!(first.as_slice(), [event(old, IN_ATTRIB, b""), event(old, IN_DELETE_SELF, b"")].concat());
    assert!(!inodes.collect_dirty(&first, &mut HashSet::default()));
    assert!(inodes.retired.contains(&old), "EINVAL still leaves IN_IGNORED pending");

    root.isolated_file("row", "replacement");
    arm_before_next_read(&mut inodes, &row);
    assert!(inodes.cover(&paths), "the old IN_IGNORED must leave the replacement covered");
    assert!(inodes.retired.is_empty());
    assert!(inodes.watches_inode(&row));
    assert_eq!(inodes.counts.opens.load(Ordering::Relaxed), 1);
}
