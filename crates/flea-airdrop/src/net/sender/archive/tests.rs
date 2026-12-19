use super::*;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;

#[test]
fn a_folder_with_an_unsupported_child_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("selection");
    std::fs::create_dir(&folder).unwrap();
    for name in [b"with\\backslash".as_slice(), b"non-utf8-\xff"] {
        let rejected = folder.join(std::ffi::OsStr::from_bytes(name));
        std::fs::create_dir(&rejected).unwrap();
        let error = prepare(std::slice::from_ref(&folder), Compressor::Gzip).unwrap_err();
        assert!(error.to_string().contains(&format!("{rejected:?}")));
        std::fs::remove_dir(rejected).unwrap();
    }
}

#[test]
fn child_opens_reject_symlink_replacements_and_use_the_held_parent() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("selection");
    let outside = root.path().join("other");
    std::fs::create_dir(&parent).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::fs::create_dir(parent.join("dir")).unwrap();
    std::fs::write(parent.join("file"), b"original").unwrap();
    let held = open_source(libc::AT_FDCWD, &parent, true).unwrap();
    let fd = held.as_raw_fd();
    for (name, directory) in [("dir", true), ("file", false)] {
        let path = parent.join(name);
        let old = parent.join(format!("{name}.old"));
        std::fs::rename(&path, &old).unwrap();
        symlink(&old, &path).unwrap();
        assert!(open_source(fd, Path::new(name), directory).is_err());
    }

    let moved = root.path().join("moved");
    std::fs::rename(&parent, &moved).unwrap();
    std::fs::write(outside.join("file.old"), b"unselected").unwrap();
    symlink(outside, parent).unwrap();
    let mut file = open_source(fd, Path::new("file.old"), false).unwrap();
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "original");
}
