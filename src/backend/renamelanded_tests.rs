use super::*;
use crate::backend::iomount::{clear_stuck, is_stuck, mark_stuck, test_hold_body, BodyGuard};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal};
use crate::backend::{ops, renamecompat};
use std::cell::RefCell;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

type Hook = Box<dyn FnOnce(&Path)>;
thread_local! {
    static BEFORE_LAST_LOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

pub(super) fn before_last_look(to: &Path) {
    if let Some(hook) = BEFORE_LAST_LOOK.take() {
        hook(to);
    }
}

// The sandbox as a share of its own, under the device its files really have.
fn share(dir: &TestDir, fstype: &str) -> BodyGuard {
    let device = crate::backend::mountinfo::dev_majmin(dir.path().metadata().unwrap().dev());
    test_hold_body(format!("1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 {device} / {} rw - {fstype} remote: rw\n", dir.path().display()))
}

// A rename that landed after a pause, with other clients' work done before its step is read.
fn landed(dir: &TestDir, stuck: bool, asked: Instant, meanwhile: impl FnOnce(&Path)) -> Result<Step, FleaError> {
    let (from, to) = (dir.file("before", "payload"), dir.join("after"));
    let before = ItemIdentity::inspect(&from).unwrap();
    std::fs::rename(&from, &to).unwrap();
    meanwhile(&to);
    if stuck {
        mark_stuck(dir.path());
    }
    let step = step(&from, &to, before, asked);
    clear_stuck(dir.path());
    step
}

fn replace(to: &Path) {
    std::fs::rename(to, to.with_file_name("saved")).unwrap();
    std::fs::write(to, "somebody else's file").unwrap();
}

fn long_ago() -> Instant {
    Instant::now().checked_sub(PAUSE).unwrap()
}

#[test]
fn a_rename_that_lands_after_a_pause_can_be_undone() {
    let dir = TestDir::new("rename-after-pause");
    let (from, to) = (dir.file("before", "payload"), dir.join("after"));
    let _body = share(&dir, "fuse.sshfs");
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
fn a_source_replaced_during_the_pause_is_never_journaled() {
    let dir = TestDir::new("source-replaced");
    let (from, to) = (dir.file("before", "payload"), dir.join("after"));
    let _body = share(&dir, "fuse.sshfs");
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
    for (tag, stuck, asked) in [("target-stuck", true, Instant::now()), ("target-slow", false, long_ago())] {
        let dir = TestDir::new(tag);
        let _body = share(&dir, "fuse.sshfs");
        assert_eq!(landed(&dir, stuck, asked, replace).unwrap_err().msg, NOT_UNDOABLE, "{tag}");
        assert_eq!(landed(&dir, stuck, asked, |to| std::fs::remove_file(to).unwrap()).unwrap_err().msg, NOT_UNDOABLE, "{tag}, gone");
    }
}

#[test]
fn a_pause_in_the_last_look_is_a_pause_too() {
    for (tag, swap, kept) in [("late-target", true, false), ("late-none", false, true)] {
        let dir = TestDir::new(tag);
        let _body = share(&dir, "fuse.sshfs");
        let asked = Instant::now().checked_sub(PAUSE - Duration::from_millis(400)).unwrap();
        BEFORE_LAST_LOOK.set(Some(Box::new(move |to| {
            std::thread::sleep(Duration::from_millis(450));
            if swap {
                replace(to);
            }
        })));
        assert_eq!(landed(&dir, false, asked, |_| {}).is_ok(), kept, "{tag}");
    }
}

#[test]
fn the_read_after_a_pause_goes_past_the_kernels_memory() {
    const FORCE_SYNC: i32 = 0x2000;
    let dir = TestDir::new("rename-forced");
    let _body = share(&dir, "fuse.sshfs");
    let watch = crate::backend::statx::calls::watch(dir.path());
    assert!(landed(&dir, true, Instant::now(), |_| {}).is_ok());
    let asked = watch.flags_for("after");
    assert!(asked.iter().any(|flags| flags & FORCE_SYNC != 0), "{asked:?}");
}

#[test]
fn an_equal_item_under_another_number_counts_only_on_sshfs() {
    let renumber = |to: &Path| {
        let shown = to.metadata().unwrap().modified().unwrap();
        std::fs::rename(to, to.with_file_name("saved")).unwrap();
        std::fs::write(to, "payload").unwrap();
        std::fs::File::options().write(true).open(to).unwrap().set_modified(shown).unwrap();
    };
    for (fstype, kept) in [("fuse.sshfs", true), ("nfs4", false)] {
        let dir = TestDir::new("renumbered");
        let _body = share(&dir, fstype);
        assert_eq!(landed(&dir, true, Instant::now(), renumber).is_ok(), kept, "{fstype}");
    }
}

#[test]
fn after_a_pause_every_kind_is_refused_only_for_a_visible_difference() {
    let folder: fn(&Path) = |at| std::fs::create_dir(at).unwrap();
    let link: fn(&Path) = |at| std::os::unix::fs::symlink("elsewhere", at).unwrap();
    let unreadable: fn(&Path) = |at| {
        std::fs::write(at, "payload").unwrap();
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o000)).unwrap();
    };
    for fstype in ["fuse.sshfs", "nfs4"] {
        for (kind, make) in [("folder", folder), ("link", link), ("unreadable", unreadable)] {
            for swap in [false, true] {
                let dir = TestDir::new("paused-kind");
                let (from, to) = (dir.join("before"), dir.join("after"));
                make(&from);
                let _body = share(&dir, fstype);
                let before = ItemIdentity::inspect(&from).unwrap();
                std::fs::rename(&from, &to).unwrap();
                if swap {
                    replace(&to);
                }
                assert_eq!(step(&from, &to, before, long_ago()).is_ok(), !swap, "{kind} on {fstype}, replaced: {swap}");
            }
        }
    }
}

#[test]
fn a_quick_rename_and_a_long_copy_are_recorded_as_they_land() {
    // A mount that renames by copying takes its time and gives the item another number.
    for (fstype, asked) in [("fuse.rclone", long_ago()), ("fuse.mergerfs", long_ago()), ("fuse.sshfs", Instant::now()), ("ext4", long_ago())] {
        let dir = TestDir::new("plain-rename");
        let _body = share(&dir, fstype);
        assert!(landed(&dir, false, asked, replace).is_ok(), "{fstype}");
    }
}
