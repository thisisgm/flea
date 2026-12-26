use super::renamecompat::{
    needs_fuse_fallback_in, rename_path, test_fail_hard_link, test_fail_plain_rename,
    test_force_fallback, test_rename_mount, EINVAL, STRANDED,
};
use crate::backend::testdir::TestDir;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const TAKEN: &str = "already exists";

// Sample input: "1 0 0:3 / /tmp/x rw - nfs4 192.168.0.21:/v/x rw", the line a kernel nfs4 mount leaves in mountinfo.
fn mountinfo(root: &Path, fstype: &str) -> String {
    format!("1 0 0:3 / {} rw - {} 192.168.0.21:/v/x rw\n", root.display(), fstype)
}

// One rename as a kernel without the flag answers it, and the inode it left behind, so a copy cannot pass for a rename.
fn renamed_on_einval(from: &Path, to: &Path) -> (Result<(), crate::error::FleaError>, Option<u64>) {
    let inode = from.symlink_metadata().ok().map(|m| m.ino());
    test_force_fallback(true);
    let outcome = rename_path(from, to);
    test_force_fallback(false);
    (outcome, inode)
}

#[test]
fn an_nfs_mount_never_takes_the_copy_fallback() {
    let d = TestDir::new("nfsnocopy");
    let file = d.file("file", "body");
    let folder = d.dir("folder");
    let invalid = io::Error::from_raw_os_error(EINVAL);
    for fstype in ["nfs", "nfs4"] {
        let info = mountinfo(d.path(), fstype);
        assert!(!needs_fuse_fallback_in(&folder, &invalid, &info), "{fstype} folder must not become a network copy");
        assert!(!needs_fuse_fallback_in(&file, &invalid, &info), "{fstype} file must not become a network copy");
    }
}

fn assert_plain_directory_rename() {
    let d = TestDir::new("plainfolderrename");
    let from = d.dir("source");
    std::fs::write(from.join("inside.txt"), "body").unwrap();
    let to = d.join("renamed");
    let (outcome, inode) = renamed_on_einval(&from, &to);
    outcome.expect("a folder renames through the flagless fallback");
    assert!(from.symlink_metadata().is_err(), "the source name is gone");
    assert_eq!(std::fs::read_to_string(to.join("inside.txt")).unwrap(), "body");
    assert_eq!(Some(to.metadata().unwrap().ino()), inode, "one inode moved, nothing was copied");
}

#[test]
fn an_einval_folder_rename_is_a_plain_rename() {
    assert_plain_directory_rename();
}

#[test]
fn rclone_directory_rename_preserves_the_inode_when_plain_rename_succeeds() {
    test_rename_mount(Some("fuse.rclone"));
    assert_plain_directory_rename();
    test_rename_mount(None);
}

#[test]
fn rclone_directory_rename_copies_after_an_unsupported_plain_rename() {
    test_rename_mount(Some("fuse.rclone"));
    for code in [EINVAL, libc::ENOSYS, libc::EOPNOTSUPP, libc::EXDEV] {
        let d = TestDir::new("rclonecopyrename");
        let from = d.dir("source");
        std::fs::write(from.join("inside.txt"), "body").unwrap();
        let to = d.join("target");
        test_fail_plain_rename(code);
        let (outcome, inode) = renamed_on_einval(&from, &to);
        outcome.unwrap_or_else(|error| panic!("rename errno {code}: {}", error.msg));
        assert!(!from.exists());
        assert_eq!(
            std::fs::read_to_string(to.join("inside.txt")).unwrap(),
            "body"
        );
        assert_ne!(Some(to.metadata().unwrap().ino()), inode, "errno {code}");
    }
    test_rename_mount(None);
}

#[test]
fn an_einval_file_rename_keeps_its_inode() {
    let d = TestDir::new("nfsfileplain");
    let from = d.file("source.txt", "body");
    let to = d.join("renamed.txt");
    let (outcome, inode) = renamed_on_einval(&from, &to);
    outcome.expect("a file renames through the flagless fallback");
    assert!(from.symlink_metadata().is_err(), "the source name is gone");
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "body");
    assert_eq!(Some(to.metadata().unwrap().ino()), inode, "one inode moved, nothing was copied");
}

#[test]
fn rclone_einval_rename_onto_a_taken_name_refuses_every_kind() {
    test_rename_mount(Some("fuse.rclone"));
    let d = TestDir::new("rclonetaken");
    let folder = d.dir("folder");
    std::fs::write(folder.join("keep.txt"), "folder body").unwrap();
    let file = d.file("file.txt", "file body");
    // An empty folder is the one a plain rename would replace, so it is the target that proves the check.
    let empty = d.dir("empty");
    let full = d.dir("full");
    std::fs::write(full.join("keep.txt"), "full body").unwrap();
    for (from, to) in [(&folder, &empty), (&folder, &full), (&file, &empty), (&file, &d.file("taken.txt", "taken body"))] {
        let (outcome, _) = renamed_on_einval(from, to);
        let error = outcome.expect_err("a taken name is refused, never replaced");
        assert_eq!(error.msg, TAKEN, "{} onto {}", from.display(), to.display());
        assert!(from.symlink_metadata().is_ok(), "the refused source stays where it was");
    }
    test_rename_mount(None);
    assert!(empty.is_dir() && std::fs::read_dir(&empty).unwrap().next().is_none(), "the empty folder was not replaced");
    assert_eq!(std::fs::read_to_string(full.join("keep.txt")).unwrap(), "full body");
    assert_eq!(std::fs::read_to_string(folder.join("keep.txt")).unwrap(), "folder body");
}

#[test]
fn megafs_directory_rename_preserves_the_inode_when_plain_rename_succeeds() {
    test_rename_mount(Some("fuse.megafs"));
    assert_plain_directory_rename();
    test_rename_mount(None);
}

#[test]
fn megafs_file_rename_preserves_the_inode_without_hard_links() {
    let d = TestDir::new("megafsfilenolink");
    let from = d.file("source.txt", "body");
    let to = d.join("renamed.txt");
    test_rename_mount(Some("fuse.megafs"));
    test_fail_hard_link(Some(libc::ENOSYS));
    let (outcome, inode) = renamed_on_einval(&from, &to);
    test_rename_mount(None);
    outcome.expect("a file moves through plain rename when hard links are unsupported");
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "body");
    assert_eq!(Some(to.metadata().unwrap().ino()), inode, "one inode moved, nothing was copied");
}

#[test]
fn megafs_directory_rename_copies_only_after_einval_or_exdev_from_plain_rename() {
    test_rename_mount(Some("fuse.megafs"));
    for code in [EINVAL, libc::EXDEV] {
        let d = TestDir::new("megafscopyplain");
        let from = d.dir("source");
        std::fs::write(from.join("inside.txt"), "body").unwrap();
        let to = d.join("target");
        test_fail_plain_rename(code);
        let (outcome, inode) = renamed_on_einval(&from, &to);
        outcome.unwrap_or_else(|error| panic!("rename errno {code}: {}", error.msg));
        assert!(!from.exists());
        assert_eq!(std::fs::read_to_string(to.join("inside.txt")).unwrap(), "body");
        assert_ne!(Some(to.metadata().unwrap().ino()), inode, "errno {code} copied");
    }
    test_rename_mount(None);
}

#[test]
fn megafs_einval_rename_onto_a_taken_name_refuses_every_kind() {
    test_rename_mount(Some("fuse.megafs"));
    let d = TestDir::new("megafstaken");
    let folder = d.dir("folder");
    std::fs::write(folder.join("keep.txt"), "folder body").unwrap();
    let file = d.file("file.txt", "file body");
    let empty = d.dir("empty");
    let full = d.dir("full");
    std::fs::write(full.join("keep.txt"), "full body").unwrap();
    for (from, to) in [(&folder, &empty), (&folder, &full), (&file, &empty), (&file, &d.file("taken.txt", "taken body"))] {
        let (outcome, _) = renamed_on_einval(from, to);
        let error = outcome.expect_err("a taken name is refused, never replaced");
        assert_eq!(error.msg, TAKEN, "{} onto {}", from.display(), to.display());
        assert!(from.symlink_metadata().is_ok(), "the refused source stays where it was");
    }
    test_rename_mount(None);
    assert!(empty.is_dir() && std::fs::read_dir(&empty).unwrap().next().is_none(), "the empty folder was not replaced");
    assert_eq!(std::fs::read_to_string(full.join("keep.txt")).unwrap(), "full body");
    assert_eq!(std::fs::read_to_string(folder.join("keep.txt")).unwrap(), "folder body");
}

// One rename on NFS. Another computer takes its step as the server is asked about the old name, and until that question is out
// a plain stat answers what was there before.
fn renamed_on_nfs(d: &TestDir, other: impl FnOnce() + Send + 'static) -> Result<(), crate::error::FleaError> {
    let from = d.join("a1.txt");
    let info = format!("1 0 {} / / rw - nfs4 nas:/ rw\n", crate::backend::mountinfo::dev_majmin(from.metadata().unwrap().dev()));
    let _mount = crate::backend::iomount::test_hold_body(info);
    crate::backend::opsreq::destdir::test_hook::after_check(&d.join("a1.asked"), 1, other);
    renamed_on_einval(&from, &d.join("c1.txt")).0
}

fn saved(at: &Path) {
    let new = at.with_extension("new");
    std::fs::write(&new, "newer").unwrap();
    std::fs::rename(new, at).unwrap();
}

fn read(d: &TestDir, name: &str) -> Option<String> {
    std::fs::read_to_string(d.join(name)).ok()
}

// NFS links by the handle of a file, which another computer can have moved aside: its new file stays where it is.
#[test]
fn an_nfs_rename_keeps_the_file_that_took_the_old_name() {
    let d = TestDir::new("nfs-rename-fresh");
    let (at, aside) = (d.file("a1.txt", "old"), d.join("aside.txt"));
    // The newer file has two names as well, so its count of names does not tell it apart.
    let two = d.join("two.txt");
    let renamed = renamed_on_nfs(&d, move || {
        std::fs::rename(&at, aside).unwrap();
        saved(&at);
        std::fs::hard_link(&at, two).unwrap();
    });
    let stopped = renamed.unwrap_err();
    assert!(stopped.msg.contains("look at both names"));
    // The window ends the edit and reads the folder again for this kind, once the path is the asked one.
    assert_eq!((stopped.where_.as_str(), stopped.path), (STRANDED, d.join("c1.txt").display().to_string()));
    assert_eq!((read(&d, "a1.txt"), read(&d, "aside.txt")), (Some("newer".into()), Some("old".into())));
}

// The new name was taken over at once, so the old one is the last name of that text.
#[test]
fn an_nfs_rename_keeps_a_file_whose_new_name_was_taken() {
    let d = TestDir::new("nfs-rename-taken");
    let (_, to) = (d.file("a1.txt", "old"), d.join("c1.txt"));
    renamed_on_nfs(&d, move || saved(&to)).unwrap_err();
    assert_eq!((read(&d, "a1.txt"), read(&d, "c1.txt")), (Some("old".into()), Some("newer".into())));
}

// Another computer can save at the new name at any moment, so a rename that stops never removes that name.
#[test]
fn an_nfs_rename_that_stops_leaves_the_new_name() {
    let d = TestDir::new("nfs-rename-gone");
    let at = d.file("a1.txt", "old");
    renamed_on_nfs(&d, move || std::fs::remove_file(at).unwrap()).unwrap_err();
    assert_eq!(read(&d, "c1.txt").as_deref(), Some("old"));
}

// A save just before the link: both names hold the new file, which is the one that was renamed.
#[test]
fn an_nfs_rename_takes_a_file_saved_just_before_its_link() {
    let d = TestDir::new("nfs-rename-saved");
    let held = super::renamecompat::batch::fake::serve(None, 0, false);
    let at = d.file("a1.txt", "old");
    held.0.at_link(move |_| saved(&at));
    renamed_on_nfs(&d, || {}).unwrap();
    assert_eq!((read(&d, "a1.txt"), read(&d, "c1.txt")), (None, Some("newer".into())));
}

// Two names of one file: the rename goes by a third one, which the message has to name, and the request is known by the old one.
#[test]
fn an_nfs_case_rename_that_stops_answers_for_the_old_name() {
    let d = TestDir::new("nfs-rename-case");
    let (at, twin) = (d.file("a1.txt", "old"), d.join("A1.txt"));
    std::fs::hard_link(&at, &twin).unwrap();
    let info = format!("1 0 {} / / rw - nfs4 nas:/ rw\n", crate::backend::mountinfo::dev_majmin(at.metadata().unwrap().dev()));
    let _mount = crate::backend::iomount::test_hold_body(info);
    let newer = at.clone();
    crate::backend::opsreq::destdir::test_hook::after_check(&d.join("a1.asked"), 1, move || saved(&newer));
    test_force_fallback(true);
    let stopped = rename_path(&at, &twin).unwrap_err();
    assert_eq!((stopped.where_.as_str(), stopped.path.as_str()), (STRANDED, at.to_str().unwrap()));
    let temp = std::fs::read_dir(d.path()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).find(|name| name.starts_with(".flea-case-")).unwrap();
    assert!(stopped.msg.contains(&temp) && stopped.msg.contains("look at both names"), "{}", stopped.msg);
    let old = Some("old".to_string());
    assert_eq!((read(&d, "a1.txt"), read(&d, "A1.txt"), read(&d, &temp)), (Some("newer".into()), old.clone(), old));
}
