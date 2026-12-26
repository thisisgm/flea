use super::*;
use crate::backend::collide::CANCELLED;
use crate::backend::mergeapply::{replacing_deferred, Deferred};
use crate::backend::testdir::TestDir;
use crate::backend::undo::Step;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::atomic::AtomicBool;

#[test]
fn remote_replace_uses_mount_trash_and_puts_back_in_the_held_folder() {
    let root = TestDir::new("remote-replace");
    crate::backend::hometrash::set_test_trash_root(None);
    for (slot, fs) in ["nfs4", "fuse.sshfs"].into_iter().enumerate() {
        let top = root.dir(&format!("mount-{slot}")).canonicalize().unwrap();
        super::super::test_set_mount_body(Some(format!(
            "1 0 0:99 / {} rw - {fs} srv:/vol rw\n",
            top.display()
        )));
        super::super::test_set_mount_options(Some(Default::default()));
        let folder = top.join("dest");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("old.txt");
        let cancel = AtomicBool::new(false);
        let mut deferred = Deferred::begin();
        std::fs::write(&file, "old bytes").unwrap();
        let mut steps = Vec::new();
        replacing_deferred(&file, &mut steps, &mut deferred, &cancel, |_| {
            std::fs::write(&file, "new bytes").unwrap();
            Ok(())
        })
        .unwrap();
        deferred.settle(&mut steps);
        let [Step::Trashed(entry)] = steps.as_slice() else {
            panic!("one trash step expected")
        };
        let trash = top.join(format!(
            ".Trash-{}",
            crate::backend::manifestdir::current_uid()
        ));
        assert_eq!(
            std::fs::metadata(&trash).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let record = super::super::resolve(&entry.uri).unwrap();
        assert_eq!(
            std::fs::read_to_string(&record.path).unwrap(),
            "old bytes"
        );
        let record = std::fs::read_to_string(trash.join("info").join(super::super::info_name(record.path.file_name().unwrap()))).unwrap();
        assert!(record.lines().any(|line| line == "Path=dest/old.txt"));
        std::fs::remove_file(&file).unwrap();
        crate::backend::trash::restore(entry).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old bytes");

        let held = destdir::DestDir::recorded(&folder).unwrap();
        let held_item = held.at().join("old.txt");
        let mut deferred = Deferred::begin();
        let result = deferred.trash_one(&held_item, &cancel);
        assert_eq!(
            result.unwrap_err(),
            crate::backend::hometrash::HOME_TRASH_FAILED
        );
        let large = 16 * 1024 * 1024;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(large)
            .unwrap();
        let mut steps = Vec::new();
        let renamed = top.join("renamed");
        let error = replacing_deferred(&held_item, &mut steps, &mut deferred, &cancel, |_| {
            std::fs::rename(&folder, &renamed).unwrap();
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(&file, "different folder").unwrap();
            Err(crate::error::FleaError {
                where_: "transfer".into(),
                path: String::new(),
                msg: CANCELLED.into(),
            })
        })
        .unwrap_err();
        assert_eq!(error.msg, CANCELLED);
        assert!(steps.is_empty());
        let mut restored = std::fs::File::open(renamed.join("old.txt")).unwrap();
        assert_eq!(restored.metadata().unwrap().len(), large);
        let mut prefix = [0; 9];
        restored.read_exact(&mut prefix).unwrap();
        assert_eq!(&prefix, b"old bytes");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "different folder");
    }
    super::super::test_set_mount_body(None);
    super::super::test_set_mount_options(None);
}

#[test]
fn r4_replace_reprepares_a_replaced_trash_directory() {
    let d = TestDir::new("replace-stale-trash");
    let top = d.dir("mnt");
    let first = d.file("mnt/first", "first old item");
    let second = d.file("mnt/second", "second old item");
    let mut batch = Batch::default();
    let cancel = AtomicBool::default();
    rename(&mut batch, &first, top.clone(), &cancel).unwrap().unwrap();
    let trash = top.join(format!(".Trash-{}", crate::backend::manifestdir::current_uid()));
    let files = trash.join("files");
    let retired = trash.join("retired");
    std::fs::rename(&files, &retired).unwrap();
    std::fs::create_dir(&files).unwrap();
    std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o700)).unwrap();
    let kept = std::fs::read_dir(&retired).unwrap().next().unwrap().unwrap().file_name();
    std::fs::rename(retired.join(&kept), files.join(&kept)).unwrap();
    rename(&mut batch, &second, top, &cancel).unwrap().unwrap();
    assert_eq!(std::fs::read_dir(retired).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(files).unwrap().count(), 2);
    assert_eq!(std::fs::read_dir(trash.join("info")).unwrap().count(), 2);
}

#[test]
fn r4_replace_parent_count_does_not_multiply_trash_descriptors() {
    let d = TestDir::new("replace-trash-descriptors");
    let top = d.dir("mnt");
    let mut batch = Batch::default();
    let cancel = AtomicBool::default();
    let count = || {
        std::fs::read_dir("/proc/self/fd").unwrap().flatten()
            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
            .filter(|path| path.starts_with(&top)).count()
    };
    let mut held_after_first = 0;
    for n in 0..1000 {
        d.dir(&format!("mnt/{n}"));
        let original = d.file(&format!("mnt/{n}/item-{n}"), "old item");
        rename(&mut batch, &original, top.clone(), &cancel).unwrap().unwrap();
        if n == 0 {
            held_after_first = count();
        }
        assert_eq!(count(), held_after_first, "descriptors after parent {n}");
    }
}
