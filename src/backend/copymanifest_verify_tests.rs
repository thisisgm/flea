use crate::backend::copyfile::{copy_any, verify_copied_tree, Progress};
use crate::backend::opsreq::transferitem::partial_step;
use crate::backend::testdir::TestDir;
use crate::backend::undo::ItemIdentity;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::Duration;

thread_local! {
    pub(super) static AFTER_LEND: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

#[test]
fn a_cancel_after_lending_search_mode_keeps_the_copy_journalable() {
    for reason in ["cancel", "read", "changed"] {
        let d = TestDir::new("verify-lent-mode");
        let from = d.dir("source");
        d.file("source/one", "ours");
        let to = d.join("copy");
        let cancel = Arc::new(AtomicBool::new(false));
        let mut durability = crate::backend::durable::Durability::begin(d.path());
        let mut p = Progress {
            cancel: &cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None, manifest: None,
            durability: Some(&mut durability), for_move: false, copied_entries: 0,
        };
        copy_any(&from, &to, &mut p).unwrap();
        fs::set_permissions(&to, fs::Permissions::from_mode(0o670)).unwrap();
        let before = ItemIdentity::inspect(&to).unwrap();
        let mut published = Some(before.clone());
        let (stop, at) = (cancel.clone(), to.join("one"));
        AFTER_LEND.with(|slot| slot.set(Some(Box::new(move || {
            std::thread::sleep(Duration::from_millis(20));
            match reason {
                "cancel" => stop.store(true, Ordering::Relaxed),
                "read" => fs::remove_file(at).unwrap(),
                _ => fs::write(at, "theirs").unwrap(),
            }
        }))));
        let mut error = verify_copied_tree(&mut p, &to, &mut published).unwrap_err();
        let current = ItemIdentity::inspect(&to).unwrap();
        let mode = to.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o670);
        assert!(current.changed_after(&before));
        if reason == "changed" {
            assert_eq!(published, Some(before));
        } else {
            assert_eq!(published, Some(current));
        }
        p.partial = Some(to.clone());
        p.durability.as_mut().unwrap().landed = published;
        let made = partial_step(&from, ItemIdentity::inspect(&from).unwrap(), &mut p, &mut error);
        fs::set_permissions(&to, fs::Permissions::from_mode(0o770)).unwrap();
        assert_eq!(made.is_some(), reason != "changed", "{reason}: {error:?}");
    }
}
