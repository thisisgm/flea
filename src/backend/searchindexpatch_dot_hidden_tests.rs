use super::*;
use crate::backend::testdir::TestDir;

fn index_with_hidden_subtree() -> (TestDir, Index) {
    let d = TestDir::new("search-dot-hidden-subtree");
    d.dir("sub");
    d.file("sub/old.txt", "");
    let mut index = Index::new();
    assert!(index.patch_dir(d.path(), Path::new(""), false, ""));
    assert_eq!(index.len(), 2);

    d.file(".hidden", "sub\n");
    assert!(index.patch_dir(d.path(), Path::new(""), false, ""));
    assert_eq!(index.len(), 0);
    d.file("sub/new.txt", "");
    (d, index)
}

#[test]
fn dot_hidden_subtree_refuses_a_queued_patch() {
    let (d, mut index) = index_with_hidden_subtree();
    assert!(!index.patch_dir(d.path(), Path::new("sub"), false, ""));
    assert_eq!(index.len(), 0);
}

#[test]
fn dot_hidden_subtree_refuses_a_queued_reset() {
    let (d, mut index) = index_with_hidden_subtree();
    assert!(!index.reset_tree(d.path(), Path::new("sub"), false, "", None));
    assert_eq!(index.len(), 0);
}

#[test]
fn dot_hidden_patch_updates_visible_flags_across_row_moves() {
    let d = TestDir::new("search-dot-hidden-flags");
    d.file("old.txt", "");
    d.dir("sub");
    d.file("sub/quiet.txt", "");
    d.file("sub/.hidden", "quiet.txt\n.hidden\n");
    let mut index = Index::new();
    assert!(index.patch_dir(d.path(), Path::new(""), true, ""));
    assert!(index.patch_dir(d.path(), Path::new("sub"), true, ""));

    let flag = |index: &Index, name: &str| {
        (0..index.len())
            .map(|row| index.result(row))
            .find(|row| row.0 == name)
            .unwrap()
            .2
    };
    assert!(!flag(&index, "old.txt"));
    assert!(flag(&index, "sub/quiet.txt"));
    assert!(flag(&index, "sub/.hidden"));

    // Removing old.txt swaps one of sub's rule-hidden tail rows into old.txt's slot without re-reading sub.
    std::fs::remove_file(d.join("old.txt")).unwrap();
    assert!(index.patch_dir(d.path(), Path::new(""), true, ""));
    let (moves, _) = index.last_patch();
    assert!(moves.iter().any(|&(at, last)| at != last));
    assert!(flag(&index, "sub/quiet.txt"));
    assert!(flag(&index, "sub/.hidden"));

    // Dropping quiet.txt from sub/.hidden clears its rule-hidden flag in place.
    d.file("sub/.hidden", ".hidden\n");
    assert!(index.patch_dir(d.path(), Path::new("sub"), true, ""));
    assert!(!flag(&index, "sub/quiet.txt"));
    assert!(flag(&index, "sub/.hidden"));

    d.file("new.txt", "");
    d.file(".hidden", "new.txt\n");
    assert!(index.patch_dir(d.path(), Path::new(""), true, ""));
    assert!(flag(&index, "new.txt"));
}

#[test]
fn dot_hidden_compaction_keeps_rule_hidden_flags() {
    let d = TestDir::new("search-dot-hidden-compact");
    d.file("gone.txt", "");
    d.file("visible.txt", "");
    d.file("quiet.txt", "");
    d.file(".hidden", "quiet.txt\n");
    let mut index = Index::new();
    assert!(index.patch_dir(d.path(), Path::new(""), true, ""));

    let flag = |index: &Index, name: &str| {
        (0..index.len())
            .map(|row| index.result(row))
            .find(|row| row.0 == name)
            .unwrap()
            .2
    };
    assert!(flag(&index, "quiet.txt"));
    assert!(!flag(&index, "visible.txt"));

    std::fs::remove_file(d.join("gone.txt")).unwrap();
    index.retired_bytes = 1024 * 1024;
    assert!(index.patch_dir(d.path(), Path::new(""), true, ""));
    assert_eq!(index.compactions, 1);
    assert!(flag(&index, "quiet.txt"));
    assert!(!flag(&index, "visible.txt"));
}
