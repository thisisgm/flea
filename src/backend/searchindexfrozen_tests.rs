use super::*;
use crate::backend::testdir::TestDir;

impl Index {
    // Puts the index past both reclamation thresholds, so its next patch compacts it.
    pub(crate) fn retire_all(&mut self) {
        self.retired_bytes = usize::MAX / 2;
    }
}

fn table(index: &Index) -> Vec<(String, bool, bool)> {
    (0..index.len()).map(|row| index.result(row)).collect()
}

fn tree(name: &str) -> (TestDir, Index) {
    let d = TestDir::new(name);
    let mut index = Index::new();
    for folder in ["a", "a/deep", "b"] {
        d.dir(folder);
        index.push(folder, true);
        for file in 0..20 {
            d.file(&format!("{folder}/f{file:02}"), "");
            index.push(format!("{folder}/f{file:02}"), false);
        }
    }
    (d, index)
}

#[test]
fn frozen_rows_read_the_same_through_patches_resets_and_a_compaction() {
    let (d, mut index) = tree("frozenrows");
    let before = table(&index);
    index.freeze_rows();
    assert_eq!(index.with_frozen(table), Some(before.clone()));
    for file in ["a/f03", "a/deep/f00", "b/f19"] {
        let gone = d.join(file);
        d.assert_contains(&gone);
        std::fs::remove_file(gone).unwrap();
    }
    d.file("a/new", "");
    assert!(index.patch_dir(d.path(), Path::new("a"), false, ""));
    assert_eq!(index.with_frozen(table), Some(before.clone()));
    std::fs::rename(d.join("b"), d.join("moved")).unwrap();
    assert!(index.reset_tree(d.path(), Path::new("b"), false, "", None));
    assert!(index.patch_dir(d.path(), Path::new(""), false, ""));
    assert_eq!(index.with_frozen(table), Some(before.clone()));
    index.retire_all();
    assert!(index.patch_dir(d.path(), Path::new("a/deep"), false, ""));
    assert_eq!(index.compactions, 1);
    assert_eq!(index.with_frozen(table), Some(before));
    // The live rows are untouched by those reads.
    let live = table(&index);
    assert_eq!(live.len(), 61);
    assert!(
        live.iter().any(|row| row.0 == "moved/f18") && !live.iter().any(|row| row.0 == "a/f03")
    );
    index.release_frozen();
    assert!(index.with_frozen(table).is_none());
}

#[test]
fn has_path_tells_a_gone_entry_from_one_of_the_same_name_elsewhere() {
    let (d, mut index) = tree("frozenpath");
    for path in ["a", "a/f03", "a/deep", "a/deep/f03", "b/f03"] {
        assert!(index.has_path(Path::new(path)), "{path}");
    }
    let gone = d.join("a/f03");
    d.assert_contains(&gone);
    std::fs::remove_file(gone).unwrap();
    assert!(index.patch_dir(d.path(), Path::new("a"), false, ""));
    for path in ["a/f03", "f03", "deep/f03", "a/none/f03", "a/f0", "none"] {
        assert!(!index.has_path(Path::new(path)), "{path}");
    }
    assert!(index.has_path(Path::new("b/f03")));
}
