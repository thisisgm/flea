use super::*;

#[test]
fn complete_remote_copy_undo_bounds_discovery_and_never_builds_removal_stamps() {
    use crate::backend::copyfile::{deep, stamps};
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    for fstype in ["nfs", "fuse.sshfs"] {
        let d = TestDir::new("remote-undo-discovery");
        let (source, target) = (d.dir("from"), d.join("to"));
        d.dir("from/sub");
        d.file("from/sub/ours", "ours");
        let mut handle = copy(&source, &target, true).unwrap();
        handle.test_complete();
        let step = copied_partial(&source, &target, ItemIdentity::inspect(&source).unwrap(), Some(handle)).unwrap();
        let mut journal = journal("copy", step);
        let _mount = mounted(d.path(), fstype);
        for index in 0..100 {
            std::fs::create_dir(target.join("sub").join(index.to_string())).unwrap();
        }
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        stamps::begin();
        let outcome = deep::count_discovery(move || { count.fetch_add(1, Ordering::Relaxed); }, || journal.undo());
        assert!(outcome.is_err(), "{fstype}");
        assert_eq!(seen.load(Ordering::Relaxed), 3, "{fstype}");
        assert!(stamps::take().is_some(), "Undo did not allocate or take move stamps");
        assert!(target.join("sub/ours").is_file());
    }
}
