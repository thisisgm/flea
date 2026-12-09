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
    d.file("quiet.txt", "");
    d.file("old.txt", "");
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
    assert!(!flag(&index, "old.txt"));

    std::fs::remove_file(d.join("old.txt")).unwrap();
    d.file("new.txt", "");
    d.file(".hidden", "new.txt\n");
    assert!(index.patch_dir(d.path(), Path::new(""), true, ""));
    assert!(!flag(&index, "quiet.txt"));
    assert!(flag(&index, "new.txt"));
}
