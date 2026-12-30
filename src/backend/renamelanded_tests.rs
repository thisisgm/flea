use super::*;
use crate::backend::iomount::{clear_stuck, is_stuck, mark_stuck, test_hold_body, BodyGuard, STUCK_TTL};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal};
use crate::backend::{ops, renamecompat};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

fn step(from: &Path, to: &Path, before: ItemIdentity) -> Result<Step, FleaError> {
    super::step(from, to, to, before, false)
}

// The sandbox as a share of its own, under the device its files really have. No disk is 0:0, so the root never answers for it.
fn share(dir: &TestDir, fstype: &str) -> BodyGuard {
    let device = crate::backend::mountinfo::dev_majmin(dir.path().metadata().unwrap().dev());
    test_hold_body(format!("1 0 0:0 / / rw - ext4 /dev/a rw\n30 1 {device} / {} rw - {fstype} remote: rw\n", dir.path().display()))
}

// A rename that landed while the server was silent, with other clients' work done before its step is read.
fn landed(dir: &TestDir, meanwhile: impl FnOnce(&Path)) -> Result<Step, FleaError> {
    let (from, to) = (dir.file("before", "payload"), dir.join("after"));
    let before = ItemIdentity::inspect(&from).unwrap();
    std::fs::rename(&from, &to).unwrap();
    meanwhile(&to);
    mark_stuck(dir.path());
    let step = step(&from, &to, before);
    clear_stuck(dir.path());
    step
}

fn replace(to: &Path) {
    std::fs::rename(to, to.with_file_name("saved")).unwrap();
    std::fs::write(to, "somebody else's file").unwrap();
}

#[test]
fn a_rename_that_lands_after_a_silence_can_be_undone() {
    let dir = TestDir::new("rename-after-silence");
    let (from, to) = (dir.file("before", "payload"), dir.join("after"));
    let _body = share(&dir, "nfs4");
    let (mount, other) = (dir.path().to_path_buf(), dir.join("other"));
    mark_stuck(&other);
    renamecompat::test_force_fallback(true);
    let paused = mount.clone();
    // The look at the new name ran out of time while the server was silent.
    renamecompat::test_before_fallback_link(Some(Box::new(move || mark_stuck(&paused))));
    let result = ops::rename(&from, "after");
    let (ours, others) = (is_stuck(&mount, STUCK_TTL), is_stuck(&other, STUCK_TTL));
    clear_stuck(&mount);
    clear_stuck(&other);
    let (renamed, steps) = result.expect("the landed rename has an undo step");
    assert_eq!((renamed, steps.len()), (to.clone(), 1));
    assert!(!ours, "the server answered, so its mark is gone");
    assert!(others, "another server's mark stays");
    let mut journal = Journal::new();
    journal.push(Entry { op: "rename".into(), steps });
    assert_eq!(journal.undo().unwrap(), "rename");
    assert!(!to.exists());
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "payload");
}

#[test]
fn a_source_replaced_during_the_silence_is_never_journaled() {
    let dir = TestDir::new("source-replaced");
    let (from, to) = (dir.file("before", "payload"), dir.join("after"));
    let _body = share(&dir, "nfs4");
    renamecompat::test_force_fallback(true);
    let (mount, source) = (dir.path().to_path_buf(), from.clone());
    renamecompat::test_before_fallback_link(Some(Box::new(move || {
        replace(&source);
        mark_stuck(&mount);
    })));
    let error = ops::rename(&from, "after").expect_err("the moved file is not the one the user renamed");
    clear_stuck(dir.path());
    assert_eq!((error.where_.as_str(), error.path.as_str(), error.msg.as_str()), ("journal", to.to_str().unwrap(), NOT_UNDOABLE));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "somebody else's file");
}

#[test]
fn a_target_replaced_after_the_rename_is_never_journaled() {
    let dir = TestDir::new("target-replaced");
    let _body = share(&dir, "nfs4");
    assert_eq!(landed(&dir, replace).unwrap_err().msg, NOT_UNDOABLE);
    assert_eq!(landed(&dir, |to| std::fs::remove_file(to).unwrap()).unwrap_err().msg, NOT_UNDOABLE, "gone");
}

#[test]
fn the_read_after_a_silence_goes_past_the_kernels_memory() {
    const FORCE_SYNC: i32 = 0x2000;
    let dir = TestDir::new("rename-forced");
    let _body = share(&dir, "nfs4");
    let watch = crate::backend::statx::calls::watch(dir.path());
    assert!(landed(&dir, |_| {}).is_ok());
    let asked = watch.flags_for("after");
    assert!(asked.iter().any(|flags| flags & FORCE_SYNC != 0), "{asked:?}");
}

#[test]
fn after_a_silence_only_a_kind_the_server_can_show_again_is_journaled() {
    let folder: fn(&Path) = |at| std::fs::create_dir(at).unwrap();
    let link: fn(&Path) = |at| std::os::unix::fs::symlink("elsewhere", at).unwrap();
    let unreadable: fn(&Path) = |at| {
        std::fs::write(at, "payload").unwrap();
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o000)).unwrap();
    };
    for fstype in ["fuse.sshfs", "nfs4"] {
        for (kind, make) in [("folder", folder), ("link", link), ("unreadable", unreadable)] {
            for swap in [false, true] {
                let dir = TestDir::new("silent-kind");
                let (from, to) = (dir.join("before"), dir.join("after"));
                make(&from);
                let _body = share(&dir, fstype);
                let before = ItemIdentity::inspect(&from).unwrap();
                std::fs::rename(&from, &to).unwrap();
                if swap {
                    replace(&to);
                }
                mark_stuck(dir.path());
                let step = step(&from, &to, before);
                clear_stuck(dir.path());
                let shown = fstype != "fuse.sshfs";
                assert_eq!(step.is_ok(), shown && !swap, "{kind} on {fstype}, replaced: {swap}");
            }
        }
    }
}

#[test]
fn a_slow_server_keeps_undo_for_an_item_that_was_just_edited() {
    // The look before the rename knows nothing of the edit, as when sshfs answers it from memory.
    let edited = |fstype: &str, folder: bool| {
        let dir = TestDir::new("slow-edit");
        let _body = share(&dir, fstype);
        let (from, to) = (dir.join("before"), dir.join("after"));
        if folder { std::fs::create_dir(&from).unwrap() } else { std::fs::write(&from, "payload").unwrap() }
        let source = from.clone();
        renamecompat::test_force_fallback(true);
        renamecompat::test_before_fallback_link(Some(Box::new(move || {
            std::fs::write(if folder { source.join("new") } else { source }, "payload and more").unwrap();
            // The server is slow and answers every look.
            std::thread::sleep(std::time::Duration::from_millis(1100));
        })));
        let (_, steps) = ops::rename(&from, "after").expect("nobody else put an item there");
        let mut journal = Journal::new();
        journal.push(Entry { op: "rename".into(), steps });
        assert_eq!(journal.undo().unwrap(), "rename");
        assert!(from.exists() && !to.exists(), "{fstype}, folder: {folder}");
    };
    std::thread::scope(|scope| {
        for (fstype, folder) in [("fuse.sshfs", false), ("fuse.sshfs", true), ("fuse.gvfsd-fuse", false), ("nfs4", false), ("nfs4", true)] {
            scope.spawn(move || edited(fstype, folder));
        }
    });
}

#[test]
fn gvfs_recovery_refuses_a_replacement_with_the_same_reported_identity() {
    let dir = TestDir::new("gvfs-equal-replacement");
    let _body = share(&dir, "fuse.gvfsd-fuse");
    let (from, to, saved) = (dir.file("before", "payload"), dir.join("after"), dir.join("saved"));
    let original = from.metadata().unwrap();
    let (dev, _, kind, size, mtime, ctime, _) = ItemIdentity::record(&original).to_parts();
    std::fs::rename(&from, &to).unwrap();
    std::fs::rename(&to, &saved).unwrap();
    std::fs::write(&to, "another").unwrap();
    std::fs::File::options().write(true).open(&to).unwrap().set_modified(original.modified().unwrap()).unwrap();
    let replacement = to.metadata().unwrap();
    // GVfs reports the same inode for the new name after replacement, and supplies no birth time.
    let before = ItemIdentity::from_parts(dev, replacement.ino(), kind, size, mtime, ctime, None);
    assert!(before.unedited(&ItemIdentity::record(&replacement)));

    mark_stuck(dir.path());
    let result = step(&from, &to, before);
    clear_stuck(dir.path());
    let mut journal = Journal::new();
    if let Ok(step) = &result {
        journal.push(Entry { op: "rename".into(), steps: vec![step.clone()] });
    }
    let undo = journal.undo();
    assert_eq!(std::fs::read_to_string(&to).ok().as_deref(), Some("another"), "{undo:?}");
    assert!(!from.exists());
    assert_eq!(std::fs::read_to_string(saved).unwrap(), "payload");
    assert_eq!(result.unwrap_err().msg, NOT_UNDOABLE);
}

#[test]
fn sshfs_recovery_refuses_a_same_size_and_mtime_replacement() {
    let dir = TestDir::new("sshfs-equal-replacement");
    let _body = share(&dir, "fuse.sshfs");
    let step = landed(&dir, |to| {
        let mtime = to.metadata().unwrap().modified().unwrap();
        std::fs::rename(to, to.with_file_name("saved")).unwrap();
        std::fs::write(to, "another").unwrap();
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::File::options().write(true).open(to).unwrap().set_modified(mtime).unwrap();
    });
    let mut journal = Journal::new();
    if let Ok(step) = &step {
        journal.push(Entry { op: "rename".into(), steps: vec![step.clone()] });
    }
    let undo = journal.undo();
    assert_eq!(std::fs::read_to_string(dir.join("after")).ok().as_deref(), Some("another"), "{undo:?}");
    assert!(!dir.join("before").exists());
    assert_eq!(std::fs::read_to_string(dir.join("saved")).unwrap(), "payload");
    assert_eq!(step.unwrap_err().msg, NOT_UNDOABLE);
}

#[test]
fn sshfs_recovery_refuses_a_file_open_denied_by_default_permissions() {
    let dir = TestDir::new("sshfs-open-denied");
    let _body = share(&dir, "fuse.sshfs");
    let step = landed(&dir, |to| {
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o000)).unwrap();
        if unsafe { libc::geteuid() } != 0 {
            let denied = std::fs::File::open(to).unwrap_err();
            assert_eq!(denied.raw_os_error(), Some(libc::EACCES));
        }
    });
    assert_eq!(step.unwrap_err().msg, NOT_UNDOABLE);
}

#[test]
#[ignore = "requires an unprivileged SSHFS mount and the OpenSSH SFTP server"]
fn sshfs_default_permissions_cache_is_never_used_for_recovery() {
    use std::process::Command;

    struct Mount<'a>(&'a Path);
    impl Drop for Mount<'_> {
        fn drop(&mut self) {
            let _ = Command::new("fusermount3").arg("-uz").arg(self.0).status();
        }
    }

    let dir = TestDir::new("sshfs-default-permissions");
    let backing = dir.dir("backing");
    let mounted = dir.dir("mount");
    let wrapper = dir.file("sftp", "#!/bin/sh\nexec /usr/lib/openssh/sftp-server\n");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let original = dir.file("backing/before", "payload");
    std::fs::set_permissions(&original, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(Command::new("sshfs")
        .arg(format!("fixture:{}", backing.display()))
        .arg(&mounted)
        .arg("-o")
        .arg(format!("default_permissions,ssh_command={}", wrapper.display()))
        .status().unwrap().success());
    let _mount = Mount(&mounted);

    let from = mounted.join("before");
    let to = mounted.join("after");
    let before = ItemIdentity::inspect(&from).unwrap();
    std::fs::hard_link(&from, &to).unwrap();
    std::fs::remove_file(&from).unwrap();
    let saved = backing.join("saved");
    let replacement = backing.join("after");
    std::fs::rename(&replacement, &saved).unwrap();
    std::fs::write(&replacement, "somebody else's replacement").unwrap();

    // The kernel asks again, but the SSHFS directory cache still describes the unreadable original.
    assert!(crate::backend::statx::refresh(&to));
    let cached = to.symlink_metadata().unwrap();
    assert_eq!((cached.len(), cached.mode() & 0o777), (7, 0));
    assert_eq!(std::fs::File::open(&to).unwrap_err().raw_os_error(), Some(libc::EACCES));
    mark_stuck(&mounted);
    let result = step(&from, &to, before);
    clear_stuck(&mounted);
    let mut journal = Journal::new();
    if let Ok(step) = &result {
        journal.push(Entry { op: "rename".into(), steps: vec![step.clone()] });
    }
    let undo = journal.undo();
    assert_eq!(std::fs::read_to_string(replacement).ok().as_deref(), Some("somebody else's replacement"), "{undo:?}");
    assert!(!original.exists());
    assert!(saved.exists());
    assert_eq!(result.unwrap_err().msg, NOT_UNDOABLE);
}
