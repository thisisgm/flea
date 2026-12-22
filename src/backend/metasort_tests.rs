use super::*;
use crate::backend::birthtime::get;
use crate::backend::dirsize::walk_all;
use crate::backend::testdir::TestDir;
use std::time::{Duration, SystemTime};

// A tree where each key disagrees with the others, the shape tests/protocol.sh builds too: 2 is the
// larger file and the oldest entry, 3 the smaller and the newest, 11 is older than 1, and 1 holds
// a 512-byte file so its walked size is above 11's whatever the two directory entries measure.
// Pushed in an order that is none of the answers.
fn tree(tag: &str) -> (TestDir, Listing) {
    let d = TestDir::new(tag);
    d.dir("1");
    d.dir("11");
    d.file("1/x", &"x".repeat(512));
    d.file("2", "00000");
    d.file("3", "0");
    stamp(&d.join("2"), 1000);
    stamp(&d.join("11"), 1001);
    stamp(&d.join("1"), 1002);
    stamp(&d.join("3"), 1003);
    let mut l = Listing::new();
    l.push("3", false);
    l.push("1", true);
    l.push("2", false);
    l.push("11", true);
    (d, l)
}

fn stamp(path: &Path, seconds: u64) {
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    std::fs::File::open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

fn names(l: &Listing) -> String {
    (0..l.len())
        .map(|i| l.name(i))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn size_lists_directories_by_walked_size_then_files_by_size() {
    let (d, mut l) = tree("sizeasc");
    sort_by_stat(&mut l, d.path(), SortBy::Size, false, false);
    // 1 walks larger than 11, so a build ordering folders by name answers 1 11 3 2.
    assert_eq!(names(&l), "11 1 3 2");
}

// Hidden files last on the stat orders with folders still first inside each block.
#[test]
fn hidden_last_keeps_dotfiles_after_visible_for_stat_orders() {
    let d = TestDir::new("sizehidden");
    d.dir("Work");
    d.dir(".cache");
    d.file("notes.md", &"x".repeat(64));
    d.file(".bashrc", "x");
    stamp(&d.join("notes.md"), 1003);
    stamp(&d.join(".bashrc"), 1004);
    stamp(&d.join("Work"), 1001);
    stamp(&d.join(".cache"), 1002);
    let pushed = || {
        let mut l = Listing::new();
        for (name, dir) in [
            ("notes.md", false),
            (".bashrc", false),
            ("Work", true),
            (".cache", true),
        ] {
            l.push(name, dir);
        }
        l
    };
    for by in [SortBy::Size, SortBy::Mtime, SortBy::Btime] {
        for desc in [false, true] {
            let mut l = pushed();
            sort_by_stat(&mut l, d.path(), by, desc, true);
            let got = names(&l);
            let first_hidden = got
                .split(' ')
                .position(|n| n.starts_with('.'))
                .expect("dotfiles");
            let parts: Vec<&str> = got.split(' ').collect();
            assert!(
                parts[..first_hidden].iter().all(|n| !n.starts_with('.')),
                "{by:?} desc={desc} keeps every visible entry first: {got}"
            );
            assert!(
                parts[first_hidden..].iter().all(|n| n.starts_with('.')),
                "{by:?} desc={desc} keeps every dotfile last: {got}"
            );
            let mut off = pushed();
            sort_by_stat(&mut off, d.path(), by, desc, false);
            assert_ne!(
                names(&off),
                got,
                "{by:?} desc={desc} must differ with the flag off"
            );
        }
    }
    // Folders still lead each block, by walked size and by time alike.
    let mut l = pushed();
    sort_by_stat(&mut l, d.path(), SortBy::Mtime, false, true);
    assert_eq!(names(&l), "Work notes.md .cache .bashrc");
    let mut sized = pushed();
    sort_by_stat(&mut sized, d.path(), SortBy::Size, false, true);
    assert_eq!(names(&sized), "Work notes.md .cache .bashrc");
}

#[test]
fn size_descending_keeps_directories_first_and_reverses_inside_each_group() {
    let (d, mut l) = tree("sizedesc");
    sort_by_stat(&mut l, d.path(), SortBy::Size, true, false);
    assert_eq!(names(&l), "1 11 2 3");
}

#[test]
fn mtime_orders_both_groups_by_time_directories_still_first_in_both_directions() {
    let (d, mut l) = tree("mtime");
    sort_by_stat(&mut l, d.path(), SortBy::Mtime, false, false);
    assert_eq!(
        names(&l),
        "11 1 2 3",
        "a build that lost the grouping answers 2 11 1 3"
    );
    sort_by_stat(&mut l, d.path(), SortBy::Mtime, true, false);
    assert_eq!(names(&l), "1 11 3 2");
}

#[test]
fn unavailable_birth_times_follow_yazi_option_order_and_never_use_mtime() {
    let mut l = Listing::new();
    l.push("z", false);
    l.push("a", false);
    let missing = Path::new("/missing");
    sort_by_stat(&mut l, missing, SortBy::Btime, false, false);
    assert_eq!(names(&l), "a z");
    sort_by_stat(&mut l, missing, SortBy::Btime, true, false);
    assert_eq!(names(&l), "z a");
}

#[test]
fn birth_time_sort_keeps_unavailable_entries_on_the_explicit_side() {
    let d = TestDir::new("tui17-birth-order");
    d.file("z-present", "x");
    let mut l = Listing::new();
    l.push("z-present", false);
    l.push("a-absent", false);
    sort_by_stat(&mut l, d.path(), SortBy::Btime, false, false);
    assert_eq!(names(&l), "a-absent z-present");
    sort_by_stat(&mut l, d.path(), SortBy::Btime, true, false);
    assert_eq!(names(&l), "z-present a-absent");
}

// Issue 535: the older file holds the newer mtime, so an order by mtime or by name answers the reverse.
#[test]
fn issue_535_birth_time_orders_two_real_files_against_their_mtimes() {
    let d = TestDir::new("birth-real-pair");
    let (older, newer) = ("z-older", "a-newer");
    d.file(older, "x");
    let Some(first) = get(&d.join(older)) else {
        eprintln!("skipped: this filesystem reports no birth time");
        return;
    };
    // File timestamps advance with the kernel tick, so the second file is made again until its birth is later.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        d.file(newer, "x");
        if get(&d.join(newer)).expect("the first file reported a birth time") > first {
            break;
        }
        assert!(Instant::now() < deadline, "the file clock never advanced");
        std::fs::remove_file(d.join(newer)).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    stamp(&d.join(older), 2000);
    stamp(&d.join(newer), 1000);
    let mut l = Listing::new();
    l.push(newer, false);
    l.push(older, false);
    sort_by_stat(&mut l, d.path(), SortBy::Btime, false, false);
    assert_eq!(names(&l), "z-older a-newer");
    sort_by_stat(&mut l, d.path(), SortBy::Btime, true, false);
    assert_eq!(names(&l), "a-newer z-older");
    sort_by_stat(&mut l, d.path(), SortBy::Mtime, false, false);
    assert_eq!(
        names(&l),
        "a-newer z-older",
        "the mtimes disagree with the births"
    );
}

#[test]
fn equal_keys_fall_back_to_name_order_so_the_listing_is_the_same_every_run() {
    let d = TestDir::new("sizetie");
    let set = ["b", "a", "B", "file_10", "file_2"];
    for n in set {
        d.file(n, "same");
    }
    let mut once = Listing::new();
    let mut again = Listing::new();
    for n in set {
        once.push(n, false);
    }
    for n in set.iter().rev() {
        again.push(n, false);
    }
    sort_by_stat(&mut once, d.path(), SortBy::Size, false, false);
    sort_by_stat(&mut again, d.path(), SortBy::Size, false, false);
    assert_eq!(
        names(&once),
        "a B b file_2 file_10",
        "the tie-break is the name order, digits by value"
    );
    assert_eq!(names(&once), names(&again), "whatever readdir said");
}

#[test]
fn a_vanished_row_sorts_as_empty_and_an_empty_listing_does_not_panic() {
    let d = TestDir::new("sizegone");
    d.file("real", "abc");
    let mut l = Listing::new();
    l.push("real", false);
    // Named to sort after real by name, so this can only pass on size.
    l.push("zzz-gone", false);
    sort_by_stat(&mut l, d.path(), SortBy::Size, false, false);
    assert_eq!(
        names(&l),
        "zzz-gone real",
        "the zeroes stat_range would send sort as the smallest"
    );
    let mut empty = Listing::new();
    let (pass, sort, _) = sort_by_stat(&mut empty, d.path(), SortBy::Mtime, true, false);
    assert_eq!(empty.len(), 0);
    assert!(pass >= 0.0 && sort >= 0.0);
}

#[test]
fn the_gather_moves_spans_and_leaves_every_name_and_flag_intact() {
    let (d, mut l) = tree("gather");
    let mut before: Vec<(String, bool)> = (0..l.len())
        .map(|i| (l.name(i).to_string(), l.is_dir(i)))
        .collect();
    sort_by_stat(&mut l, d.path(), SortBy::Mtime, true, false);
    let mut after: Vec<(String, bool)> = (0..l.len())
        .map(|i| (l.name(i).to_string(), l.is_dir(i)))
        .collect();
    before.sort();
    after.sort();
    assert_eq!(
        before, after,
        "a sort is a permutation of the rows and nothing else"
    );
}

#[path = "metasort_walk_tests.rs"]
mod walk;

#[path = "metasort_keyed_tests.rs"]
mod keyed_order;

#[test]
fn unstable_stat_orders_keep_finder_ties_and_identical_gio_spellings() {
    let d = TestDir::new("metasort-gio-ties");
    let mut l = Listing::new();
    for (i, name) in ["file_2", "file_1", "File_01", "file_01", "file_01"]
        .into_iter()
        .enumerate()
    {
        l.push_entry(name, false, i == 4);
    }
    for (by, desc, expected) in [
        (SortBy::Size, false, [2, 3, 4, 1, 0]),
        (SortBy::Mtime, true, [0, 1, 3, 4, 2]),
    ] {
        let mut sorted = l.clone();
        let offsets = |l: &Listing| l.spans.iter().map(|s| s.off).collect::<Vec<_>>();
        let input = offsets(&l);
        sort_by_stat(&mut sorted, d.path(), by, desc, false);
        assert_eq!(offsets(&sorted), expected.map(|i| input[i]));
    }
}
