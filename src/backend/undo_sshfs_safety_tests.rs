use super::{date, device, mounted, redo, rename, set_date};
use crate::backend::undo::{Entry, ItemIdentity, Journal, copied};
use crate::backend::{iomount, mountinfo, newfolder, testdir::TestDir};
use std::fs::{self, DirBuilder, File};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, symlink};
use std::path::Path;

fn rename_redo_keeps_copy_identity(folder: bool, shared: bool) {
    let dir = TestDir::new("undo-sshfs-rebase");
    let (source, a, b, replacement) = (dir.join("x"), dir.join("a"), dir.join("b"), dir.join("replacement"));
    let payload = |path: &Path| if folder { path.join("child") } else { path.to_path_buf() };

    if folder {
        for path in [&source, &a, &replacement] {
            fs::create_dir(path).unwrap();
        }
    }
    fs::write(payload(&replacement), "theirs").unwrap();
    fs::write(payload(&source), "before").unwrap();
    fs::copy(payload(&source), payload(&a)).unwrap();

    let _mount = mounted(dir.path(), "fuse.sshfs");
    let runtime = dir.join("runtime");
    let open_shared = || {
        let mut journal = Journal::new();
        journal.attach_test_shared(runtime.clone());
        journal
    };
    let mut journal = Journal::new();
    if shared {
        DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        journal = open_shared();
    }

    let source_identity = ItemIdentity::inspect(&source).unwrap();
    journal.push(Entry {
        op: "copy".into(),
        steps: vec![copied(&source, &a, source_identity).unwrap()],
    });
    rename(&mut journal, &[(&a, &b)]);
    assert_eq!(journal.undo().unwrap(), "rename");

    let original = File::open(&a).unwrap();
    let original_meta = original.metadata().unwrap();
    let aside = dir.join("aside");
    fs::rename(&a, &aside).unwrap();
    fs::rename(&replacement, &a).unwrap();
    set_date(&a, original_meta.modified().unwrap());
    let replacement_meta = a.symlink_metadata().unwrap();
    assert_ne!(original_meta.ino(), replacement_meta.ino());
    assert_eq!(original_meta.len(), replacement_meta.len());
    assert_eq!(original_meta.modified().unwrap(), replacement_meta.modified().unwrap());

    if shared {
        journal = open_shared();
    }
    assert_eq!(redo(&mut journal).unwrap(), "rename");
    assert_eq!(fs::read_to_string(payload(&b)).unwrap(), "theirs");
    if shared {
        journal = open_shared();
    }
    assert_eq!(journal.undo().unwrap(), "rename");
    let result = journal.undo();
    assert!(result.unwrap_err().msg.contains("the copied item changed"));
    assert_eq!(fs::read_to_string(payload(&a)).unwrap(), "theirs");
    assert_eq!(a.symlink_metadata().unwrap().ino(), replacement_meta.ino());
    assert!(!b.exists());
}

#[test]
fn sshfs_redo_replacement_keeps_older_file_copy_strict() {
    rename_redo_keeps_copy_identity(false, false);
}

#[test]
fn sshfs_redo_replacement_keeps_older_folder_copy_strict() {
    rename_redo_keeps_copy_identity(true, false);
}

#[test]
fn sshfs_redo_replacement_keeps_shared_file_copy_strict() {
    rename_redo_keeps_copy_identity(false, true);
}

#[test]
fn sshfs_redo_replacement_keeps_shared_folder_copy_strict() {
    rename_redo_keeps_copy_identity(true, true);
}

#[test]
fn sshfs_path_through_a_link_does_not_relax_local_identity() {
    let dir = TestDir::new("undo-sshfs-local-link");
    let remote = dir.dir("remote");
    let local = dir.dir("local");
    let through = remote.join("link");
    symlink(&local, &through).unwrap();
    let local_dev = local.metadata().unwrap().dev();
    let remote_dev = mountinfo::dev_majmin(local_dev ^ 1);
    let _mount = iomount::test_hold_body(format!(
        "1 0 {} / / rw - ext4 /dev/a rw\n2 1 {remote_dev} / {} rw - fuse.sshfs me@nas:/ rw\n",
        device(&local), remote.display()
    ));
    let (a, b) = (through.join("a"), through.join("b"));
    let local_b = local.join("b");
    fs::write(&a, "before").unwrap();
    let mut journal = Journal::new();
    rename(&mut journal, &[(&a, &b)]);
    let original = File::open(&local_b).unwrap();
    let was = date(&local_b);
    fs::remove_file(&local_b).unwrap();
    fs::write(&local_b, "theirs").unwrap();
    set_date(&local_b, was);
    assert_ne!(original.metadata().unwrap().ino(), local_b.metadata().unwrap().ino());

    assert!(journal.undo().is_err());
    assert!(!a.exists());
    assert_eq!(fs::read_to_string(&local_b).unwrap(), "theirs");
}

#[test]
fn sshfs_redo_refuses_a_replaced_destination_parent_link() {
    let dir = TestDir::new("redo-sshfs-parent-link");
    let (aa, bb, link, aside) = (dir.dir("aa"), dir.dir("bb"), dir.join("p"), dir.join("original-p"));
    symlink("aa", &link).unwrap();
    let _mount = mounted(dir.path(), "fuse.sshfs");
    let mut journal = Journal::new();
    let (_, steps) = newfolder::mkdir(&link, "new").unwrap();
    journal.push(Entry { op: "mkdir".into(), steps });
    assert_eq!(journal.undo().unwrap(), "mkdir");

    fs::rename(&link, &aside).unwrap();
    symlink("bb", &link).unwrap();
    assert!(std::process::Command::new("touch").args(["-h", "-r"])
        .arg(&aside).arg(&link).status().unwrap().success());
    assert_ne!(aside.symlink_metadata().unwrap().ino(), link.symlink_metadata().unwrap().ino());
    assert_eq!(aside.symlink_metadata().unwrap().modified().unwrap(), link.symlink_metadata().unwrap().modified().unwrap());

    assert!(redo(&mut journal).is_err());
    assert!(fs::read_dir(&aa).unwrap().next().is_none());
    assert!(fs::read_dir(&bb).unwrap().next().is_none());
}
