use super::{Index, Path};
use crate::backend::{
    mime::Db, picker::FileFilter, searchwalk, searchwatch::Watch, testdir::TestDir,
};
use std::{
    os::unix::fs::symlink,
    sync::{Arc, Mutex},
};

fn names(index: &Index) -> Vec<String> {
    let mut names: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    names.sort();
    names
}

fn walk(root: &Path, options: &str) -> Index {
    let mut index = Index::new();
    index.picker_filter = Some((
        FileFilter::from_line(options).unwrap(),
        Arc::new(Db::load()),
    ));
    let index = Mutex::new(index);
    searchwalk::fill(
        &index,
        root,
        false,
        false,
        "",
        &searchwalk::WalkProbes::new(),
    );
    index.into_inner().unwrap()
}

fn refresh(root: &TestDir, index: &mut Index, update: impl FnOnce()) {
    let (events, _) = crate::backend::events::channel();
    let watch = Watch::new(root.path(), false, events);
    assert!(watch.core.arm_local(Path::new(""), ""));
    update();
    watch.core.flush();
    let changes = watch.core.drain();
    assert!(!changes.failed);
    assert_eq!(changes.dirs.len(), 1);
    for rel in changes.dirs {
        assert!(index.patch_watched(root.path(), &rel, false, "", Some(&watch.core)));
    }
}

#[test]
fn search_picker_watched_refresh_keeps_the_type_glob() {
    let root = TestDir::new("picker-search-glob");
    root.file("existing.png", "");
    root.file("excluded.txt", "");
    let mut index = walk(root.path(), r#"{"pickerGlobs":["*.png"]}"#);
    assert_eq!(names(&index), ["existing.png"]);
    refresh(&root, &mut index, || {
        root.file("new.png", "");
    });
    assert_eq!(names(&index), ["existing.png", "new.png"]);
}

#[test]
fn search_picker_watched_folder_refresh_keeps_only_folders_and_folder_links() {
    let root = TestDir::new("picker-search-folders");
    let outside = TestDir::new("picker-search-link-target");
    std::fs::create_dir(outside.join("nested")).unwrap();
    std::fs::create_dir(root.join("existing")).unwrap();
    root.file("excluded.txt", "");
    symlink(outside.path(), root.join("folder-link")).unwrap();
    symlink("excluded.txt", root.join("file-link")).unwrap();
    let mut index = walk(root.path(), r#"{"pickerDirectories":true}"#);
    assert_eq!(names(&index), ["existing", "folder-link"]);
    refresh(&root, &mut index, || {
        std::fs::create_dir(root.join("new-folder")).unwrap();
        symlink(outside.path(), root.join("new-link")).unwrap();
    });
    assert_eq!(
        names(&index),
        ["existing", "folder-link", "new-folder", "new-link"]
    );
    assert!((0..index.len()).all(|row| index.result(row).1));
}
