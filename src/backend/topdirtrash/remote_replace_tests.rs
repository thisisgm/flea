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
        deferred.settle(&mut steps).expect("deferred settle");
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

fn step(location: &locations::Location, original: &Path) -> ItemOutcome {
    move_one_reporting(
        location,
        original,
        original,
        (&Default::default(), &AtomicBool::default()),
        &AtomicBool::default(),
        Some(&|payload, recorded| ready(location, payload, recorded, &|| {})),
        &|| {},
    )
}

fn count(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn r5_a_payload_under_the_reserved_name_is_kept() {
    let d = TestDir::new("replace-name-taken");
    let top = d.dir("mnt");
    let original = d.file("mnt/item", "old item");
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    let (files, info) = (loc.root.join("files"), loc.root.join("info"));
    let (at, records) = (files.clone(), info.clone());
    super::super::sshfs::test_before_rename(&original, move || {
        let record = std::fs::read_dir(records).unwrap().next().unwrap().unwrap().file_name();
        let name = record.to_str().unwrap().strip_suffix(".trashinfo").unwrap().to_string();
        std::fs::write(at.join(name), "competing payload").unwrap();
    });
    assert!(matches!(step(&loc, &original), ItemOutcome::Fallback));
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "old item");
    let kept = std::fs::read_dir(&files).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "competing payload");
    assert_eq!(count(&info), 0);
}

// The record is moved away, and another program may have saved a file of its own there. Nothing moves, and that file stays.
#[test]
fn r6_a_record_that_is_gone_or_replaced_stops_the_move() {
    for (theirs, payload) in [(None, false), (Some("somebody else's"), false), (Some("somebody else's"), true)] {
        let d = TestDir::new("replace-record-gone");
        let top = d.dir("mnt");
        let original = d.file("mnt/item", "old item");
        let loc = locations::at(&top, true).into_iter().next().unwrap();
        let (files, info) = (loc.root.join("files"), loc.root.join("info"));
        let (at, records, aside) = (files.clone(), info.clone(), d.join("aside"));
        super::super::sshfs::test_before_rename(&original, move || {
            let record = std::fs::read_dir(records).unwrap().next().unwrap().unwrap().path();
            std::fs::rename(&record, aside).unwrap();
            if let Some(theirs) = theirs {
                std::fs::write(&record, theirs).unwrap();
            }
            if payload {
                std::fs::write(at.join(record.file_stem().unwrap()), "competing payload").unwrap();
            }
        });
        assert!(matches!(step(&loc, &original), ItemOutcome::Fallback));
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "old item");
        assert_eq!((count(&files), count(&info)), (usize::from(payload), usize::from(theirs.is_some())));
        if let Some(theirs) = theirs {
            let kept = std::fs::read_dir(&info).unwrap().next().unwrap().unwrap().path();
            assert_eq!(std::fs::read_to_string(kept).unwrap(), theirs);
        }
    }
}

// The same after a move that the server refused.
#[test]
fn r6_a_refused_move_removes_only_its_own_record() {
    let d = TestDir::new("replace-refused-record");
    let top = d.dir("mnt");
    let original = d.file("mnt/item", "old item");
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    let info = loc.root.join("info");
    let records = info.clone();
    super::super::sshfs::test_before_rename(&original, move || {
        let record = std::fs::read_dir(records).unwrap().next().unwrap().unwrap().path();
        std::fs::write(record, "somebody else's").unwrap();
    });
    locations::test_fail_at(&original, Some(libc::EPERM));
    let refused = (&Default::default(), &AtomicBool::default());
    let outcome = move_one_reporting(&loc, &original, &original, refused, &AtomicBool::default(), None, &|| {});
    locations::test_fail_at(&original, None);
    assert!(matches!(outcome, ItemOutcome::Fallback));
    assert_eq!(count(&info), 1);
}

#[test]
fn r5_a_trash_swapped_after_the_record_takes_nothing() {
    for swapped in ["files", "info"] {
        let d = TestDir::new("replace-trash-swapped");
        let top = d.dir("mnt");
        let original = d.file("mnt/item", "old item");
        let loc = locations::at(&top, true).into_iter().next().unwrap();
        let (at, retired) = (loc.root.join(swapped), loc.root.join("retired"));
        let to = retired.clone();
        super::super::sshfs::test_before_rename(&original, move || {
            std::fs::rename(&at, to).unwrap();
            std::fs::create_dir(&at).unwrap();
            chmod(&at, 0o700);
        });
        assert!(matches!(step(&loc, &original), ItemOutcome::Fallback), "{swapped}");
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "old item");
        for dir in ["files", "info", "retired"] {
            assert_eq!(count(&loc.root.join(dir)), 0, "{swapped}: {dir}");
        }
    }
}

#[test]
fn r5_a_trash_that_a_restore_refuses_takes_nothing() {
    for opened in ["", "files", "info"] {
        let d = TestDir::new("replace-trash-opened");
        let top = d.dir("mnt");
        let first = d.file("mnt/first", "first old item");
        let second = d.file("mnt/second", "second old item");
        let mut batch = Batch::default();
        let cancel = AtomicBool::default();
        rename(&mut batch, &first, top.clone(), &cancel).unwrap().unwrap();
        let trash = top.join(format!(".Trash-{}", crate::backend::manifestdir::current_uid()));
        let loc = locations::at(&top, true).into_iter().next().unwrap();
        chmod(&trash.join(opened), 0o755);
        assert!(matches!(step(&loc, &second), ItemOutcome::Fallback), "{opened}");
        assert!(rename(&mut batch, &second, top, &cancel).is_none(), "{opened}");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "second old item");
        assert_eq!((count(&trash.join("files")), count(&trash.join("info"))), (1, 1));
    }
}

#[test]
fn r5_a_shared_trash_that_lost_its_sticky_bit_takes_nothing() {
    let d = TestDir::new("replace-trash-sticky");
    let top = d.dir("mnt");
    let original = d.file("mnt/item", "old item");
    let shared = d.dir("mnt/.Trash");
    chmod(&shared, 0o1777);
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    assert!(loc.root.starts_with(&shared));
    assert!(still_live(&loc, &|| {}));
    chmod(&shared, 0o777);
    assert!(matches!(step(&loc, &original), ItemOutcome::Fallback));
    assert_eq!((count(&loc.root.join("files")), count(&loc.root.join("info"))), (0, 0));
    assert!(original.exists());
}

#[test]
fn r5_a_move_whose_answer_was_lost_keeps_its_record() {
    let d = TestDir::new("replace-answer-lost");
    let top = d.dir("mnt");
    let original = d.file("mnt/item", "old item");
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    let info = loc.root.join("info");
    for (code, records) in [(libc::EPERM, 0), (libc::ETIMEDOUT, 1), (libc::EIO, 2)] {
        locations::test_fail_at(&original, Some(code));
        let outcome = step(&loc, &original);
        locations::test_fail_at(&original, None);
        assert_eq!(matches!(outcome, ItemOutcome::Transport(_)), records > 0, "{code}");
        assert_eq!(count(&info), records, "{code}");
        assert!(original.exists());
    }
}

// The whole Replace step asks for the last look, on its own thread, not only the helper above.
#[test]
fn r6_replace_takes_the_last_look() {
    let d = TestDir::new("replace-last-look");
    let top = d.dir("mnt").canonicalize().unwrap();
    let original = d.file("mnt/item", "old item").canonicalize().unwrap();
    let info = top.join(format!(".Trash-{}/info", crate::backend::manifestdir::current_uid()));
    let (at, aside) = (info.clone(), d.join("aside"));
    super::super::sshfs::test_before_rename(&original, move || {
        let record = std::fs::read_dir(at).unwrap().next().unwrap().unwrap().path();
        std::fs::rename(record, aside).unwrap();
    });
    let (mut batch, cancel) = (Batch::default(), AtomicBool::default());
    assert!(rename(&mut batch, &original, top.clone(), &cancel).is_none());
    assert!(d.join("aside").exists(), "the step ran as far as the last look");
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "old item");
    assert_eq!((count(&info), count(&info.with_file_name("files"))), (0, 0));
}

// The rename says that the item is not there, and it is not. For Replace the server may have moved it, so its record stays; Delete goes on as before.
#[test]
fn r6_an_item_gone_during_the_move_keeps_its_record() {
    let d = TestDir::new("replace-item-gone");
    let top = d.dir("mnt");
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    for (replace, records) in [(false, 0), (true, 1)] {
        let original = d.file("mnt/item", "old item");
        let (from, aside) = (original.clone(), d.join("aside"));
        super::super::sshfs::test_before_rename(&original, move || std::fs::rename(from, aside).unwrap());
        let outcome = if replace {
            step(&loc, &original)
        } else {
            super::super::sshfs::move_one(&loc, &original, &Default::default(), &AtomicBool::default(), &AtomicBool::default())
        };
        assert_eq!(matches!(outcome, ItemOutcome::Transport(_)), replace);
        assert_eq!(matches!(outcome, ItemOutcome::Missing), !replace);
        assert_eq!(count(&loc.root.join("info")), records);
    }
}
