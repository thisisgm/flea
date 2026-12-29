use super::*;
use super::test_support::{assert_cleared, assert_unwatched, listing, Fixture, FOREIGN_WD};
use crate::backend::inotifyburst::EVENT_HEADER;
use crate::backend::inotifyburst::event;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::symlink;

#[test]
fn search_fs3ra_directory_alias_handoff_keeps_the_shared_watch_armed() {
    let root = Fixture::new();
    root.dir("real");
    root.file("real/a", "a");
    root.file("real/b", "b");
    symlink("real", root.join("alias")).unwrap();
    let mut cache = Cache::default();
    cache.window(root.path(), &listing(&["real/a"]), 0, 1, "");
    let wd = cache.watches[&root.join("real")];
    cache.window(root.path(), &listing(&["real/a", "alias/b"]), 0, 2, "");
    assert_eq!(cache.watches[&root.join("alias")], wd);
    assert_eq!(cache.refs[&wd], 2);
    cache.window(root.path(), &listing(&["alias/b"]), 0, 1, "");
    assert_eq!(cache.refs[&wd], 1);
    let fd = cache.fd.as_ref().unwrap();
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd())).unwrap();
    // Sample input: inotify wd:1 ino:a001 sdev:800013 mask:fce ignored_mask:0 fhandle-bytes:8 fhandle-type:1 f_handle:01a0
    assert!(info.lines().any(|line| line.split_whitespace().any(|field| field == format!("wd:{wd:x}"))));
    let before = cache.misses;
    cache.window(root.path(), &listing(&["alias/b"]), 0, 1, "");
    assert_eq!(cache.misses, before);
    cache.clear();
    assert_unwatched(cache.fd.as_ref().unwrap());
}

#[test]
fn search_fs3ra_directory_self_and_malformed_events_remove_all_coverage() {
    let root = Fixture::new();
    root.file("row", "row");
    let mut events: Vec<_> = [IN_MOVE_SELF, IN_DELETE_SELF, IN_UNMOUNT]
        .into_iter().map(|mask| event(FOREIGN_WD, mask, b"")).collect();
    events.push(vec![0u8; EVENT_HEADER - 1]);
    events.push(event(FOREIGN_WD, IN_MODIFY, b"name")[..EVENT_HEADER + 1].to_vec());
    for bytes in events {
        let mut cache = Cache::default();
        cache.window(root.path(), &listing(&["row"]), 0, 1, "");
        assert!(!cache.burst(&bytes));
        assert_cleared(&cache);
    }
}

#[test]
fn repeated_directory_overflow_and_exhausted_drains_bound_retired_watches() {
    let root = Fixture::new();
    let mut queue = File::options().read(true).write(true).create_new(true).open(root.join("queue")).unwrap();
    let mut events = event(FOREIGN_WD, IN_Q_OVERFLOW, b"");
    while events.len() <= READ_BUFFER_BYTES * DRAIN_READ_LIMIT {
        events.extend(event(FOREIGN_WD, IN_MODIFY, b""));
    }
    queue.write_all(&events).unwrap();

    let mut cache = Cache::default();
    for round in 0..8 {
        // A new overflow arrives before the preceding watch removals can be acknowledged.
        queue.seek(SeekFrom::Start(0)).unwrap();
        if cache.fd.is_none() { cache.fd = Some(queue.try_clone().unwrap().into()); }
        for wd in (round * 100 + 1)..=(round + 1) * 100 {
            cache.watches.insert(root.join(&wd.to_string()), wd);
            cache.refs.insert(wd, 1);
        }
        // inotify_rm_watch returns EINVAL for the replay file, as for an already removed watch.
        cache.drain();
        assert_eq!(queue.stream_position().unwrap(), (READ_BUFFER_BYTES * DRAIN_READ_LIMIT) as u64);
        assert!(cache.watches.is_empty() && cache.refs.is_empty());
        assert!(cache.retired.len() <= ROW_CAP, "round {round}: {} retired watches", cache.retired.len());
    }
    assert!(cache.fd.is_none());
    assert_eq!(cache.retired.capacity(), 0);

    let watched = root.dir("watched");
    let mut rows = Listing::new();
    rows.push("watched", true);
    cache.window(root.path(), &rows, 0, 1, "");
    assert!(cache.watches.contains_key(&watched) && cache.entries.contains_key(&watched));
    let misses = cache.misses;
    cache.window(root.path(), &rows, 0, 1, "");
    assert_eq!(cache.misses, misses, "the recovered watch permits cache hits");
    root.isolated_file("watched/child", "new");
    cache.drain();
    assert!(!cache.entries.contains_key(&watched), "a directory event still invalidates the recovered row");
    assert_eq!(cache.counts.closes_inline.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn directory_overflow_discards_descriptor_when_retired_limit_is_exceeded() {
    let root = Fixture::new();
    root.isolated_file("row", "row");
    let mut cache = Cache::default();
    cache.window(root.path(), &listing(&["row"]), 0, 1, "");
    assert!(!cache.watches.is_empty());
    // These pending acknowledgments belong to distinct watches, outside the current wd range.
    cache.retired.extend((i32::MAX - ROW_CAP as i32)..i32::MAX);

    assert!(!cache.burst(&event(FOREIGN_WD, IN_Q_OVERFLOW, b"")));
    assert!(cache.fd.is_none() && cache.watches.is_empty() && cache.refs.is_empty());
    assert_eq!(cache.retired.capacity(), 0);
    assert!(cache.entries.is_empty() && cache.requested.is_empty());
}
