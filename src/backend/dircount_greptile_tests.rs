use super::*;
use crate::backend::dirsizereq::{queue_dircounts, queue_dirsizes, report_done, start_next};
use crate::backend::dirsizeworker::Worker;
use crate::backend::events::{channel, Event};
use crate::backend::fifotest;
use crate::backend::scan::scan;
use crate::backend::state::State;
use crate::backend::testdir::TestDir;
use std::fs;
use std::time::Duration;

fn now_plus(ms: u64) -> Instant {
    Instant::now() + Duration::from_millis(ms)
}

#[test]
fn dot_hidden_names_are_excluded_when_hidden_off_and_included_when_hidden_on() {
    let dir = TestDir::new("dircount-dot-hidden");
    let sub = dir.dir("folder");
    fs::write(sub.join("visible.txt"), b"v").unwrap();
    fs::write(sub.join("secret.txt"), b"s").unwrap();
    fs::write(sub.join(".hidden"), b"secret.txt\n").unwrap();

    let visible_listing = scan(sub.to_str().unwrap(), false).unwrap().0;
    let all_listing = scan(sub.to_str().unwrap(), true).unwrap().0;
    assert_eq!(visible_listing.len(), 1);
    assert_eq!(all_listing.len(), 3);

    let count_visible = count_children(&sub, false, now_plus(2000), &|| false);
    assert_eq!(
        count_visible,
        DirCount {
            items: visible_listing.len() as u64,
            partial: false,
        }
    );
    assert_eq!(count_visible.items, 1);

    let count_all = count_children(&sub, true, now_plus(2000), &|| false);
    assert_eq!(
        count_all,
        DirCount {
            items: all_listing.len() as u64,
            partial: false,
        }
    );
    assert_eq!(count_all.items, 3);
}

#[test]
fn dot_hidden_fifo_never_blocks_count_children() {
    let dir = TestDir::new("dircount-dot-hidden-fifo");
    let sub = dir.dir("folder");
    fs::write(sub.join("visible.txt"), b"v").unwrap();
    fifotest::mkfifo(&sub.join(".hidden"));

    let sub_clone = sub.clone();
    let count = fifotest::within("count_children with .hidden fifo", move || {
        count_children(&sub_clone, false, now_plus(2000), &|| false)
    });
    assert_eq!(
        count,
        DirCount {
            items: 1,
            partial: false,
        }
    );
}

#[test]
fn dircount_mode_roundtrip_returns_fresh_count_after_child_change() {
    let sandbox = TestDir::new("dircount-roundtrip");
    let sub = sandbox.dir("alpha");
    fs::write(sub.join("one.txt"), b"1").unwrap();
    fs::write(sub.join("two.txt"), b"2").unwrap();

    let (events, rx) = channel();
    let mut st = State::new(Worker::new(events));
    st.base = sandbox.path().to_path_buf();
    st.listing.push("alpha", true);
    st.generation = 7;

    // 1. Count in Item count mode -> 2 items.
    let mut out = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    report_done(&mut out, &mut st, done);
    let first_line = String::from_utf8(out).unwrap();
    assert!(
        first_line.contains(r#""items":2"#),
        "expected initial items:2, got {first_line}"
    );

    // 2. Modify children inside the folder.
    fs::write(sub.join("three.txt"), b"3").unwrap();

    // 3. Switch Folder size to Total size.
    let mut size_out = Vec::new();
    queue_dirsizes(&mut size_out, &mut st, &[0]);
    start_next(&mut st);
    let Event::DirSize(size_done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected Size event");
    };
    report_done(&mut size_out, &mut st, size_done);
    assert!(st.dircounts.is_empty());

    // 4. Switch back to Item count -> must recount and return 3, never stale 2.
    let mut roundtrip_out = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(fresh_done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected fresh DirSize event");
    };
    report_done(&mut roundtrip_out, &mut st, fresh_done);
    let fresh_line = String::from_utf8(roundtrip_out).unwrap();
    assert!(
        fresh_line.contains(r#""items":3"#),
        "expected fresh items:3 after round-trip, got {fresh_line}"
    );
}

#[test]
fn dircount_same_mode_recheck_invalidates_stale_cache_on_dir_or_dot_hidden_change() {
    let sandbox = TestDir::new("dircount-freshness");
    let sub = sandbox.dir("alpha");
    fs::write(sub.join("one.txt"), b"1").unwrap();
    fs::write(sub.join("two.txt"), b"2").unwrap();

    let (events, rx) = channel();
    let mut st = State::new(Worker::new(events));
    st.base = sandbox.path().to_path_buf();
    st.listing.push("alpha", true);
    st.generation = 9;

    // Initial count -> 2.
    let mut out = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    report_done(&mut out, &mut st, done);
    assert!(String::from_utf8(out).unwrap().contains(r#""items":2"#));

    // Adding a subdirectory changes alpha's nlink immediately regardless of timer granularity.
    fs::create_dir(sub.join("child_dir")).unwrap();
    let mut out_after_dir = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(done2) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    report_done(&mut out_after_dir, &mut st, done2);
    assert!(String::from_utf8(out_after_dir)
        .unwrap()
        .contains(r#""items":3"#));

    // Creating .hidden changes dot_hidden stamp immediately and hides one.txt -> 2.
    fs::write(sub.join(".hidden"), b"one.txt\n").unwrap();
    let mut out_after_hidden = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(done3) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    report_done(&mut out_after_hidden, &mut st, done3);
    assert!(String::from_utf8(out_after_hidden)
        .unwrap()
        .contains(r#""items":2"#));
}

#[test]
fn queue_dircounts_runs_no_loop_statx_and_worker_pins_dir_fd_without_probing_dot_hidden_on_mismatch()
{
    use crate::backend::statx::{self, AT_NO_AUTOMOUNT, AT_SYMLINK_NOFOLLOW};

    let sandbox = TestDir::new("dircount-stamp-pinned-fd");
    let sub = sandbox.dir("alpha");
    fs::write(sub.join("one.txt"), b"1").unwrap();
    fs::write(sub.join("secret.txt"), b"s").unwrap();
    fs::write(sub.join(".hidden"), b"secret.txt\n").unwrap();

    let (events, rx) = channel();
    let mut st = State::new(Worker::new(events));
    st.base = sandbox.path().to_path_buf();
    st.listing.push("alpha", true);
    st.generation = 11;

    // Populate cache for alpha in hidden=false mode (count = 1 visible file).
    let mut out = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    report_done(&mut out, &mut st, done);
    assert!(String::from_utf8(out).unwrap().contains(r#""items":1"#));
    let cached = st.dircounts.get(0).expect("cached count");

    // 1. P1: queue_dircounts on a cached row must perform ZERO statx calls on the request loop.
    let loop_watch = statx::calls::watch(sandbox.path());
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    assert!(
        loop_watch.for_name("alpha").is_empty(),
        "queue_dircounts must not stat folder on backend loop"
    );
    assert!(
        loop_watch.for_name("alpha/.hidden").is_empty(),
        "queue_dircounts must not stat .hidden on backend loop"
    );
    drop(loop_watch);

    // 2. B2: worker cache hit must stat .hidden relative to the pinned dir_fd, never AT_FDCWD.
    let hit_watch = statx::calls::watch(sandbox.path());
    start_next(&mut st);
    let Event::DirSize(hit_done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected cached DirSize event from worker");
    };
    let mut hit_out = Vec::new();
    report_done(&mut hit_out, &mut st, hit_done);
    assert!(
        String::from_utf8(hit_out).unwrap().contains(r#""items":1"#),
        "unchanged folder should verify cache hit on worker"
    );
    let hidden_calls = hit_watch.for_name("alpha/.hidden");
    assert_eq!(
        hidden_calls.len(),
        1,
        "expected exactly one pinned-fd .hidden statx on worker cache hit, got {hidden_calls:?}"
    );
    assert!(
        hidden_calls[0].relative,
        ".hidden lookup must be dir_fd-relative (not AT_FDCWD path traversal), got {:?}",
        hidden_calls[0]
    );
    assert_eq!(
        hidden_calls[0].flags & (AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT),
        AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT
    );
    drop(hit_watch);

    // 3. B2: folder stamp mismatch fails closed BEFORE probing alpha/.hidden.
    fs::create_dir(sub.join("child_dir")).unwrap();
    let miss_watch = statx::calls::watch(sandbox.path());
    assert!(!stamp_matches(
        &sub,
        DirSizeMode::Items { hidden: false },
        cached.stamp
    ));
    let miss_hidden_calls = miss_watch.for_name("alpha/.hidden");
    assert!(
        miss_hidden_calls.is_empty(),
        "folder stamp mismatch must never stat alpha/.hidden, got {miss_hidden_calls:?}"
    );
    drop(miss_watch);

    // 4. Non-directory (regular file or symlink) fails closed without touching .hidden.
    let file_path = sandbox.path().join("plain_file");
    fs::write(&file_path, b"x").unwrap();
    let link_path = sandbox.path().join("link_to_alpha");
    std::os::unix::fs::symlink(&sub, &link_path).unwrap();
    let non_dir_watch = statx::calls::watch(sandbox.path());
    assert!(!stamp_matches(
        &file_path,
        DirSizeMode::Items { hidden: false },
        cached.stamp
    ));
    assert!(!stamp_matches(
        &link_path,
        DirSizeMode::Items { hidden: false },
        cached.stamp
    ));
    assert!(non_dir_watch.for_name("plain_file/.hidden").is_empty());
    assert!(non_dir_watch.for_name("link_to_alpha/.hidden").is_empty());
    drop(non_dir_watch);

    // 5. Hidden-on mode matches on folder stamp alone and never probes .hidden.
    let (_, hidden_stamp) = count_children_stamped(&sub, true, now_plus(2000), &|| false);
    let hidden_stamp = hidden_stamp.expect("stamp for hidden=true");
    let hidden_on_watch = statx::calls::watch(sandbox.path());
    assert!(stamp_matches(
        &sub,
        DirSizeMode::Items { hidden: true },
        hidden_stamp
    ));
    assert!(hidden_on_watch.for_name("alpha/.hidden").is_empty());
}

#[test]
fn dircount_cache_is_bounded_to_240_entries() {
    let sandbox = TestDir::new("dircount-cache-cap");
    let sub = sandbox.dir("seed");
    let (_, stamp) = count_children_stamped(&sub, false, now_plus(2000), &|| false);
    let stamp = stamp.expect("valid stamp");

    let mut cache = DirCountCache::default();
    let total = CACHE_CAP + 25;
    for row in 0..total {
        cache.insert(
            row,
            CachedCount {
                count: DirCount {
                    items: row as u64,
                    partial: false,
                },
                stamp,
            },
        );
        assert!(
            cache.len() <= CACHE_CAP,
            "dircount cache exceeded cap {CACHE_CAP} at row {row}: {}",
            cache.len()
        );
    }
    assert_eq!(cache.len(), CACHE_CAP);
    for evicted in 0..25 {
        assert!(
            cache.get(evicted).is_none(),
            "oldest row {evicted} should have been evicted"
        );
    }
    for kept in 25..total {
        assert_eq!(
            cache.get(kept).expect("recent row kept").count.items,
            kept as u64
        );
    }

    // Re-inserting an existing oldest-remaining row refreshes its recency without growing len.
    cache.insert(
        25,
        CachedCount {
            count: DirCount {
                items: 999,
                partial: false,
            },
            stamp,
        },
    );
    cache.insert(
        total,
        CachedCount {
            count: DirCount {
                items: total as u64,
                partial: false,
            },
            stamp,
        },
    );
    assert_eq!(cache.len(), CACHE_CAP);
    assert_eq!(cache.get(25).expect("refreshed row kept").count.items, 999);
    assert!(
        cache.get(26).is_none(),
        "row 26 should be evicted after row 25 was refreshed"
    );
}
