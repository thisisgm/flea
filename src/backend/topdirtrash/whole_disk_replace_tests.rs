// Regression tests for Replace on whole local disks (held and not-held).
use super::*;
use crate::backend::hometrash::{
    set_test_trash_root, test_set_other_filesystem, test_take_folder_syncs,
};
use crate::backend::mergeapply::{replacing_deferred, Deferred};
use crate::backend::opsreq::destdir::DestDir;
use crate::backend::testdir::TestDir;
use crate::backend::trash::{restore, STAND_IN};
use crate::backend::undo::Step;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        test_set_mount_body(None);
        test_set_mount_options(Some(Default::default()));
        set_test_trash_root(None);
        test_set_other_filesystem(false);
        STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

fn whole_ext4(mount: &Path) -> String {
    format!(
        "29 22 259:1 / {} rw - ext4 /dev/loop0 rw\n",
        mount.display()
    )
}

fn own_trash_dir(mount: &Path) -> PathBuf {
    mount.join(format!(
        ".Trash-{}",
        crate::backend::manifestdir::current_uid()
    ))
}

fn count_gio_calls() -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |_args: &[&str]| {
            count.fetch_add(1, Ordering::Relaxed);
            None
        }));
    });
    calls
}

#[test]
fn replace_on_whole_disk_uses_disk_trash_skips_gio_and_undo_restores() {
    let _g = Guard;
    let d = TestDir::new("whole-disk-replace");
    let home = d.dir("home-trash");
    let disk = d.dir("disk");
    let sub = d.dir("disk/sub folder");
    let unheld_file = d.file("disk/sub folder/old file.txt", "old unheld");
    let held_file = d.file("disk/sub folder/held file.txt", "old held");
    set_test_trash_root(Some(home.clone()));
    test_set_other_filesystem(true);
    test_set_mount_body(Some(whole_ext4(&disk)));
    let gio_calls = count_gio_calls();

    // 1. Not-held Replace on a whole local disk.
    let _ = test_take_folder_syncs();
    let mut steps = Vec::new();
    let mut deferred = Deferred::begin();
    let cancel = AtomicBool::new(false);
    replacing_deferred(&unheld_file, &mut steps, &mut deferred, &cancel, |_| {
        std::fs::write(&unheld_file, "new unheld").unwrap();
        Ok(())
    })
    .expect("not-held replace succeeds on whole disk");
    deferred.settle(&mut steps).expect("deferred settle");
    assert_eq!(
        test_take_folder_syncs(),
        (1, 3),
        "syncs files, info, parent"
    );

    // 2. Held Replace (open folder) on a whole local disk.
    let held_dir = DestDir::recorded(&sub).expect("hold destination folder");
    let held_target = held_dir.at().join("held file.txt");
    let mut held_steps = Vec::new();
    let mut held_deferred = Deferred::begin();
    replacing_deferred(
        &held_target,
        &mut held_steps,
        &mut held_deferred,
        &cancel,
        |_| {
            std::fs::write(&held_target, "new held").unwrap();
            Ok(())
        },
    )
    .expect("held replace succeeds on whole disk");
    held_deferred.settle(&mut held_steps).expect("held deferred settle");
    held_dir.respell(&mut held_steps);
    drop(held_dir);
    assert_eq!(test_take_folder_syncs(), (1, 3), "held replace syncs once");

    assert_eq!(
        gio_calls.load(Ordering::Relaxed),
        0,
        "no gio process started"
    );
    assert!(!home.join("files").exists(), "home Trash stays empty");
    assert!(!home.join("info").exists(), "home Trash info stays empty");

    let trash = own_trash_dir(&disk);
    assert_eq!(
        trash.symlink_metadata().unwrap().permissions().mode() & 0o777,
        0o700,
        ".Trash-UID has mode 0700"
    );
    let info_unheld = std::fs::read_to_string(trash.join("info/old file.txt.trashinfo")).unwrap();
    assert!(
        info_unheld.contains("Path=sub%20folder/old%20file.txt\n"),
        "relative percent-encoded Path in .trashinfo: {info_unheld}"
    );
    let info_held = std::fs::read_to_string(trash.join("info/held file.txt.trashinfo")).unwrap();
    assert!(
        info_held.contains("Path=sub%20folder/held%20file.txt\n"),
        "held relative percent-encoded Path in .trashinfo: {info_held}"
    );

    // Passive listing, watchers, and plain Trash still leave whole disks to gio.
    assert!(
        list().is_empty(),
        "whole disk is not listed by topdirtrash::list"
    );
    assert!(
        roots().is_empty(),
        "whole disk is not watched by topdirtrash::roots"
    );
    assert!(
        !renames_to_topdir(&mut Batch::read(), &unheld_file),
        "plain Trash keeps whole disks on gio"
    );

    // Undo restores both files without starting gio.
    std::fs::remove_file(&unheld_file).unwrap();
    let [Step::Trashed(unheld_entry)] = &steps[..] else {
        panic!("expected one unheld Trashed step: {steps:?}");
    };
    restore(unheld_entry).expect("undo restores unheld replaced file");
    assert_eq!(std::fs::read_to_string(&unheld_file).unwrap(), "old unheld");

    std::fs::remove_file(&held_file).unwrap();
    let [Step::Trashed(held_entry)] = &held_steps[..] else {
        panic!("expected one held Trashed step: {held_steps:?}");
    };
    restore(held_entry).expect("undo restores held replaced file");
    assert_eq!(std::fs::read_to_string(&held_file).unwrap(), "old held");
    assert_eq!(gio_calls.load(Ordering::Relaxed), 0, "undo starts no gio");
    assert!(std::fs::read_dir(trash.join("files"))
        .unwrap()
        .next()
        .is_none());
    assert!(std::fs::read_dir(trash.join("info"))
        .unwrap()
        .next()
        .is_none());
}

#[test]
fn whole_disk_classification_excludes_ro_autofs_network_and_fuse() {
    let body = "\
28 22 259:1 /@sub /mnt/sub rw - btrfs /dev/nvme0n1p1 rw\n\
29 22 259:2 / /mnt/ext4 rw - ext4 /dev/sdb1 rw\n\
30 22 259:3 / /mnt/xfs rw - xfs /dev/sdc1 rw\n\
31 22 259:4 / /mnt/ro1 ro - ext4 /dev/sdd1 rw\n\
32 22 259:5 / /mnt/ro2 rw - ext4 /dev/sde1 ro\n\
33 22 0:40 / /mnt/auto rw - autofs systemd-1 rw\n\
34 22 0:41 / /mnt/nfs rw - nfs4 srv:/export rw\n\
35 22 0:42 / /mnt/ntfs rw - fuseblk /dev/sdf1 rw\n\
36 22 0:43 / /mnt/ssh rw - fuse.sshfs u@h:/ rw\n";
    let passive = mountinfo::mount_roots_in(body);
    assert!(passive
        .iter()
        .any(|(p, _, s)| p == Path::new("/mnt/sub") && *s));
    for p in ["/mnt/ext4", "/mnt/xfs", "/mnt/ro1", "/mnt/nfs", "/mnt/ntfs"] {
        assert!(
            passive.iter().any(|(m, _, s)| m == Path::new(p) && !*s),
            "{p} must stay unserved for passive discovery"
        );
    }
    let active = mountinfo::topdir_mounts_in(body);
    let kind = |p: &str| {
        active
            .iter()
            .find(|(m, _, _)| m == Path::new(p))
            .map(|(_, _, k)| *k)
    };
    assert_eq!(kind("/mnt/sub"), Some(TopdirKind::Local));
    assert_eq!(kind("/mnt/ext4"), Some(TopdirKind::WholeLocal));
    assert_eq!(kind("/mnt/xfs"), Some(TopdirKind::WholeLocal));
    assert_eq!(kind("/mnt/ssh"), Some(TopdirKind::Remote));
    assert_eq!(kind("/mnt/nfs"), Some(TopdirKind::Remote));
    for p in ["/mnt/ro1", "/mnt/ro2", "/mnt/auto", "/mnt/ntfs"] {
        assert_eq!(kind(p), Some(TopdirKind::None), "{p} must not be served");
    }
}

#[test]
fn whole_disk_respects_sticky_admin_trash_fallback_and_home_disk() {
    let _g = Guard;
    let d = TestDir::new("whole-disk-rules");
    let home = d.dir("home-trash");
    let disk = d.dir("disk");
    set_test_trash_root(Some(home.clone()));
    test_set_other_filesystem(true);
    test_set_mount_body(Some(whole_ext4(&disk)));

    // Sticky .Trash wins and does not create an unused .Trash-UID beside it.
    let admin = d.dir("disk/.Trash");
    std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o1777)).unwrap();
    let f1 = d.file("disk/a.txt", "one");
    let entry = rename_to_replace_topdir(&mut Batch::read(), &f1, &mut Default::default())
        .expect("sticky admin trash handled")
        .expect("rename succeeded");
    let uid = crate::backend::manifestdir::current_uid().to_string();
    assert!(admin.join(&uid).join("files/a.txt").is_file());
    assert!(!own_trash_dir(&disk).exists(), "no spurious .Trash-UID");
    restore(&entry).expect("restore from sticky .Trash/UID");
    assert_eq!(std::fs::read_to_string(&f1).unwrap(), "one");

    // Unwritable fallback: symlinked .Trash and symlinked .Trash-UID fall back to home Trash when held.
    let d2 = TestDir::new("whole-disk-fallback");
    let disk2 = d2.dir("disk");
    let away = d2.dir("away");
    std::os::unix::fs::symlink(&away, disk2.join(".Trash")).unwrap();
    std::os::unix::fs::symlink(&away, own_trash_dir(&disk2)).unwrap();
    let _ = d2.file("disk/b.txt", "two");
    test_set_mount_body(Some(whole_ext4(&disk2)));
    let held_dir = DestDir::recorded(&disk2).unwrap();
    let held_f2 = held_dir.at().join("b.txt");
    let mut steps = Vec::new();
    let mut deferred = Deferred::begin();
    replacing_deferred(
        &held_f2,
        &mut steps,
        &mut deferred,
        &AtomicBool::new(false),
        |_| {
            std::fs::write(&held_f2, "new two").unwrap();
            Ok(())
        },
    )
    .expect("held replace falls back to home Trash when disk Trash cannot be made");
    deferred.settle(&mut steps).expect("deferred settle");
    drop(held_dir);
    let kept = crate::backend::testdir::only_item(&home.join("files"));
    assert!(kept.is_file(), "fallback used home Trash");

    // Home filesystem stays with home Trash even if its mount is WholeLocal.
    test_set_other_filesystem(false);
    let f3 = d.file("disk/home.txt", "three");
    test_set_mount_body(Some(whole_ext4(&disk)));
    assert!(
        rename_to_replace_topdir(&mut Batch::read(), &f3, &mut Default::default()).is_none(),
        "home disk never uses topdir Trash"
    );
}

// Replaces dst, open in a held folder or not, and hands back what landing left and the journal steps.
fn replace(dst: &Path, held: bool, lands: bool) -> (bool, Vec<Step>) {
    let folder = held.then(|| DestDir::recorded(dst.parent().unwrap()).unwrap());
    let target = match &folder {
        Some(folder) => folder.at().join(dst.file_name().unwrap()),
        None => dst.to_path_buf(),
    };
    let mut steps = Vec::new();
    let mut deferred = Deferred::begin();
    let cancel = AtomicBool::new(false);
    let done = replacing_deferred(&target, &mut steps, &mut deferred, &cancel, |_| {
        assert!(target.symlink_metadata().is_err(), "the old item left");
        if !lands {
            return Err(flea::error::FleaError {
                where_: "transfer".into(),
                path: String::new(),
                msg: "landing failed".into(),
            });
        }
        std::fs::write(&target, "new").unwrap();
        Ok(())
    });
    deferred.settle(&mut steps).expect("deferred settle");
    if let Some(folder) = &folder {
        folder.respell(&mut steps);
    }
    (done.is_ok(), steps)
}

#[test]
fn whole_disk_folder_and_link_come_back_after_a_failed_landing_and_after_undo() {
    let _g = Guard;
    let d = TestDir::new("whole-disk-shapes");
    let home = d.dir("home-trash");
    let disk = d.dir("disk");
    d.dir("disk/in");
    set_test_trash_root(Some(home.clone()));
    test_set_other_filesystem(true);
    test_set_mount_body(Some(whole_ext4(&disk)));
    let gio_calls = count_gio_calls();
    let file = d.file("disk/in/file.txt", "old file");
    d.dir("disk/in/folder");
    let inside = d.file("disk/in/folder/inside.txt", "old inside");
    let kept = d.file("disk/kept.txt", "kept");
    let link = disk.join("in/link");
    std::os::unix::fs::symlink("../kept.txt", &link).unwrap();
    let intact = |when: &str| {
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "old file",
            "{when}"
        );
        assert_eq!(
            std::fs::read_to_string(&inside).unwrap(),
            "old inside",
            "{when}"
        );
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            Path::new("../kept.txt"),
            "{when}"
        );
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "kept", "{when}");
        for part in ["files", "info"] {
            let left = std::fs::read_dir(own_trash_dir(&disk).join(part)).unwrap();
            assert_eq!(left.count(), 0, "{part} is empty: {when}");
        }
    };
    let folder = inside.parent().unwrap();
    for held in [false, true] {
        for item in [file.as_path(), folder, link.as_path()] {
            let when = format!("held={held} {}", item.display());
            let (landed, steps) = replace(item, held, false);
            assert!(!landed && steps.is_empty(), "put back at once: {when}");
            intact(&when);

            let (landed, steps) = replace(item, held, true);
            assert!(landed, "{when}");
            let [Step::Trashed(entry)] = &steps[..] else {
                panic!("one Trashed step: {when} {steps:?}");
            };
            let name = item.file_name().unwrap();
            let moved = own_trash_dir(&disk).join("files").join(name);
            assert!(
                moved.symlink_metadata().is_ok(),
                "in the disk's Trash: {when}"
            );
            std::fs::remove_file(item).unwrap();
            restore(entry).unwrap_or_else(|e| panic!("undo {when}: {e:?}"));
            intact(&when);
        }
    }
    assert_eq!(gio_calls.load(Ordering::Relaxed), 0, "no gio started");
    assert!(!home.join("files").exists(), "home Trash stays empty");
}

#[path = "whole_disk_opt_out_tests.rs"]
mod opt_out;
