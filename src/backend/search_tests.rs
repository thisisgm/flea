use super::*;
use crate::backend::testdir::TestDir;

// Hard rule 9: every path below is inside a sandbox TestDir made and removes itself.
fn root(d: &TestDir) -> &str {
    d.path().to_str().expect("the sandbox path is utf-8")
}

fn walk_all(root: &str, query: &str, hidden: bool) -> (Listing, Search) {
    let mut s = Search::new(root, query, hidden);
    let mut l = Listing::new();
    while !s.step(&mut l) {}
    s.rank(&mut l);
    (l, s)
}

// Ranked order, which is the order the client is answered in.
fn names(l: &Listing) -> Vec<String> {
    (0..l.len()).map(|i| l.name(i).to_string()).collect()
}

fn sorted_names(l: &Listing) -> Vec<String> {
    let mut v = names(l);
    v.sort();
    v
}

#[test]
fn a_multibyte_word_splits_without_panicking() {
    assert_eq!(
        split_query("abc\u{e9}"),
        (Vec::new(), "abc\u{e9}".to_string())
    );
    assert_eq!(
        split_query("ta\u{1f5}:x"),
        (Vec::new(), "ta\u{1f5}:x".to_string())
    );
    assert_eq!(
        split_query("\u{e9}\u{e9}x TAG:Red"),
        (vec!["red".to_string()], "\u{e9}\u{e9}x".to_string())
    );
}

#[test]
fn matches_are_paths_relative_to_the_root() {
    let d = TestDir::new("rel");
    d.dir("tools/benches");
    d.file("tools/benches/bench-run.sh", "");
    d.file("unrelated.txt", "");

    let (l, s) = walk_all(root(&d), "bench", false);
    assert_eq!(
        sorted_names(&l),
        ["tools/benches", "tools/benches/bench-run.sh"]
    );
    assert_eq!(s.scanned, 4);
    // The directory match keeps its directory bit, so the client can navigate into it.
    for i in 0..l.len() {
        if l.name(i) == "tools/benches" {
            assert!(l.is_dir(i));
        }
    }
}

#[test]
fn a_query_spanning_a_separator_finds_the_file() {
    let d = TestDir::new("span");
    d.dir("downloads");
    d.file("downloads/helper.txt", "");

    let (l, _) = walk_all(root(&d), "dwnhelp", false);
    assert_eq!(names(&l), ["downloads/helper.txt"]);
}

#[test]
fn results_arrive_ranked_rather_than_in_discovery_order() {
    let d = TestDir::new("rank");
    d.dir("bench");
    d.file("bench/unrelated-notes.txt", "");
    d.file("bench.txt", "");

    let (l, _) = walk_all(root(&d), "bench", false);
    // All three carry the query whatever readdir said: the two whose own name is the query lead
    // on score, the shorter of those two leads on the tie, and the parent-only match comes last.
    assert_eq!(
        names(&l),
        ["bench", "bench.txt", "bench/unrelated-notes.txt"]
    );
}

#[test]
fn hidden_is_false_by_default_and_true_descends_dot_directories() {
    let d = TestDir::new("hidden");
    d.dir(".git");
    d.file(".git/bench.log", "");
    d.file("bench.txt", "");

    let (visible, vs) = walk_all(root(&d), "bench", false);
    assert_eq!(sorted_names(&visible), ["bench.txt"]);
    assert_eq!(vs.scanned, 1);

    let (all, _) = walk_all(root(&d), "bench", true);
    assert_eq!(sorted_names(&all), [".git/bench.log", "bench.txt"]);
}

#[test]
fn one_shot_search_honors_dot_hidden_files_and_subtrees() {
    let d = TestDir::new("search-dot-hidden");
    d.dir("bench-sub");
    d.file("bench-sub/bench-child.txt", "");
    d.file("bench-secret.txt", "");
    d.file("bench-visible.txt", "");
    d.file(".hidden", "bench-secret.txt\nbench-sub\n");

    let (visible, _) = walk_all(root(&d), "bench", false);
    assert_eq!(sorted_names(&visible), ["bench-visible.txt"]);

    let (all, _) = walk_all(root(&d), "bench", true);
    assert_eq!(
        sorted_names(&all),
        [
            "bench-secret.txt",
            "bench-sub",
            "bench-sub/bench-child.txt",
            "bench-visible.txt",
        ]
    );
}

#[test]
fn a_symlink_to_a_parent_directory_is_never_descended() {
    let d = TestDir::new("loop");
    d.dir("sub");
    d.file("sub/bench.txt", "");
    std::os::unix::fs::symlink(d.path(), d.join("sub/up")).unwrap();

    let (l, _) = walk_all(root(&d), "bench", false);
    assert_eq!(sorted_names(&l), ["sub/bench.txt"]);
}

#[test]
fn a_missing_root_finishes_with_nothing_rather_than_failing() {
    let mut s = Search::new("/definitely/not/here", "x", false);
    let mut l = Listing::new();
    assert!(s.step(&mut l));
    assert_eq!(l.len(), 0);
    assert_eq!(s.scanned, 0);
}

#[test]
fn a_step_bounds_each_directory_once_never_once_per_entry() {
    crate::backend::iomount::test_reset();
    let d = TestDir::new("stepcalls");
    for i in 0..DIRS_PER_TICK + 1 {
        d.dir(&format!("d{}", i));
    }
    let mut s = Search::new(root(&d), "zzz", false);
    let mut l = Listing::new();
    // The root read queues every child, so the first step cannot also drain them.
    assert!(!s.step(&mut l));
    assert_eq!(
        crate::backend::iomount::test_calls(),
        DIRS_PER_TICK,
        "one bound per directory read, never one per entry"
    );
}

#[test]
fn a_step_reads_a_bounded_slice_so_a_cancel_is_never_blocked() {
    let d = TestDir::new("slice");
    for i in 0..DIRS_PER_TICK + 3 {
        d.dir(&format!("d{}", i));
    }
    let mut s = Search::new(root(&d), "zzz", false);
    let mut l = Listing::new();
    // The root read queues every child, so the first step cannot also drain them.
    assert!(!s.step(&mut l));
}

#[test]
fn a_listing_the_walk_did_not_fill_is_never_reordered() {
    let s = Search::new("/definitely/not/here", "x", false);
    let mut l = Listing::new();
    l.push("b.txt", false);
    l.push("a.txt", false);
    assert!(!s.rank(&mut l));
    assert_eq!(names(&l), ["b.txt", "a.txt"]);
}

#[path = "search_tags_legacy_tests.rs"]
mod tags;
