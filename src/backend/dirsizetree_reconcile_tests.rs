// Reconciliation tests for full-walk age bounds and sub-mount changes under incremental refresh.
use super::*;
use crate::backend::dirsize::walk;
use crate::backend::dirsizewatch::{walk_watched, Pins};
use crate::backend::testdir::TestDir;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn wait_dirty(pins: &Pins) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while pins.fresh() {
        assert!(Instant::now() < deadline, "watch never saw change");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn make_tree(d: &TestDir, count: usize) -> PathBuf {
    let root = d.dir("root");
    for i in 0..count {
        let sub = root.join(format!("dir-{i}"));
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("file"), "hello").unwrap();
    }
    root
}

fn mount_line(id: u32, majmin: &str, path: &Path, fstype: &str) -> String {
    let escaped = path.to_string_lossy().replace(' ', "\\040");
    format!("{id} 1 {majmin} / {escaped} rw - {fstype} /dev/test rw\n")
}

#[test]
fn aged_tree_falls_back_to_full_walk_and_reconciles_outside_hardlink() {
    let d = TestDir::new("tree-age-reconcile");
    let root = make_tree(&d, 4);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    assert!(pins.fresh());

    // Create an outside hard link after the walk and write through it (no inotify event inside root).
    let outside = d.join("outside-link");
    std::fs::hard_link(root.join("dir-0/file"), &outside).unwrap();
    std::fs::write(&outside, "written-through-outside-link-payload").unwrap();

    // Modify a sibling subfolder so the tree becomes dirty.
    std::fs::write(root.join("dir-1/file"), "sibling-change").unwrap();
    wait_dirty(&pins);
    assert!(pins.refreshable(), "young dirty tree is still refreshable");

    // Once past MAX_REFRESH_AGE since the last full walk, incremental refresh must fall back.
    pins.tree.as_mut().unwrap().walked_at = Instant::now() - MAX_REFRESH_AGE;
    assert!(!pins.refreshable(), "aged tree must require a full walk");
    assert_eq!(pins.refresh(&root, Stop::Local(&never), ""), None);
    drop(pins);
    assert_eq!(watch.held(), 0);

    // The fallback full walk observes the outside hard link and counts the exact updated size.
    let (reconciled, fresh_pins) = walk_watched(&root, deadline, &never, &watch);
    assert_eq!(reconciled.bytes, walk(&root).bytes);
    assert!(
        !fresh_pins.fresh(),
        "outside hard link must prevent re-pinning on full walk"
    );
    drop(fresh_pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn sub_mount_changes_force_full_walk_while_unrelated_mounts_keep_refresh() {
    let d = TestDir::new("tree-submount-reconcile");
    let root = make_tree(&d, 4);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);

    // 1. An unrelated mount elsewhere on the system does not invalidate incremental refresh.
    let unrelated = mount_line(101, "8:99", Path::new("/mnt/unrelated-usb"), "ext4");
    std::fs::write(root.join("dir-0/file"), "after-unrelated-mount").unwrap();
    wait_dirty(&pins);
    let bytes = pins.refresh(&root, Stop::Local(&never), &unrelated).unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    assert!(pins.fresh());

    // 2. A new mount appearing over a clean subfolder forces a full walk.
    let sub_mount = mount_line(201, "0:99", &root.join("dir-2"), "tmpfs");
    std::fs::write(root.join("dir-0/file"), "after-submount-added").unwrap();
    wait_dirty(&pins);
    assert_eq!(pins.refresh(&root, Stop::Local(&never), &sub_mount), None);
    drop(pins);
    assert_eq!(watch.held(), 0);

    // 3. Matching recorded sub-mount refreshes; unmount or mount replacement forces full walk.
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    pins.tree.as_mut().unwrap().sub_mounts = scan::sub_mounts(&root, &sub_mount);

    std::fs::write(root.join("dir-0/file"), "same-submount-still-present").unwrap();
    wait_dirty(&pins);
    let bytes = pins.refresh(&root, Stop::Local(&never), &sub_mount).unwrap();
    assert_eq!(bytes, walk(&root).bytes);

    let replaced = mount_line(202, "0:99", &root.join("dir-2"), "tmpfs");
    std::fs::write(root.join("dir-0/file"), "submount-replaced").unwrap();
    wait_dirty(&pins);
    assert_eq!(pins.refresh(&root, Stop::Local(&never), &replaced), None);

    std::fs::write(root.join("dir-0/file"), "submount-unmounted").unwrap();
    assert_eq!(pins.refresh(&root, Stop::Local(&never), ""), None);

    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn walk_watched_skips_sub_mounts_for_autofs_and_remote_roots() {
    let d = TestDir::new("tree-skip-autofs-submounts");
    let sleeping = d.dir("sleeping share");
    std::fs::write(sleeping.join("payload"), "x".repeat(100_000)).unwrap();
    let local = make_tree(&d, 2);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;

    for fstype in ["autofs", "cifs"] {
        let mounts = mount_line(301, "0:42", &sleeping, fstype);
        let _guard = crate::backend::iomount::test_hold_body(mounts);
        scan::SUB_MOUNTS_CALLS.with(|calls| calls.set(0));
        let (size, pins) = walk_watched(&sleeping, deadline, &never, &watch);
        assert!(size.partial, "{fstype} root must be skipped");
        if fstype == "autofs" {
            assert_eq!(size.bytes, 0);
        } else {
            assert!(size.bytes < 100_000, "{fstype} must not recurse into payload");
        }
        assert!(!pins.fresh());
        assert_eq!(watch.held(), 0);
        assert_eq!(
            scan::SUB_MOUNTS_CALLS.with(std::cell::Cell::get),
            0,
            "{fstype} root must never invoke sub_mounts/canonicalize"
        );
    }

    // Positive control: a watchable local root resolves sub_mounts once after walking.
    let _guard = crate::backend::iomount::test_hold_body(String::new());
    scan::SUB_MOUNTS_CALLS.with(|calls| calls.set(0));
    let (size, pins) = walk_watched(&local, deadline, &never, &watch);
    assert!(!size.partial && pins.fresh());
    assert_eq!(scan::SUB_MOUNTS_CALLS.with(std::cell::Cell::get), 1);
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn relist_of_stale_tree_skips_loop_identity_and_refuses_autofs_before_stat() {
    let d = TestDir::new("tree-autofs-relist");
    let root = make_tree(&d, 3);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;

    // 1. Settled::get and take_dirty must not stat a stale tree on the loop thread.
    let (size, pins) = walk_watched(&root, deadline, &never, &watch);
    let mut settled = crate::backend::dirsizewatch::Settled::default();
    assert!(settled.settle(root.clone(), size.bytes, pins));
    std::fs::write(root.join("dir-0/file"), "stale-before-relist").unwrap();
    let wait_end = Instant::now() + Duration::from_secs(5);
    while settled.sizes.get(&root).is_some_and(|(_, p)| p.fresh()) {
        assert!(Instant::now() < wait_end, "watch never saw write");
        std::thread::sleep(Duration::from_millis(5));
    }
    crate::backend::dirsizewatch::IDENTITY_CALLS.with(|c| c.set(0));
    assert_eq!(settled.get(&root), None);
    let mut dirty_pins = settled
        .take_dirty(&root)
        .expect("stale tree moved to dirty");
    assert_eq!(
        crate::backend::dirsizewatch::IDENTITY_CALLS.with(std::cell::Cell::get),
        0,
        "stale Settled::get and take_dirty must never call identity(path) on the loop thread"
    );

    // 2. Tree::refresh refuses an autofs mount at or above root before stat::at(root_path).
    for mount_at in [root.as_path(), d.path()] {
        let autofs = mount_line(401, "0:42", mount_at, "autofs");
        REFRESH_STAT_CALLS.with(|c| c.set(0));
        assert_eq!(dirty_pins.refresh(&root, Stop::Local(&never), &autofs), None);
        assert_eq!(
            REFRESH_STAT_CALLS.with(std::cell::Cell::get),
            0,
            "autofs at {} must be refused before stat::at(root_path)",
            mount_at.display()
        );
    }

    // Positive control: without autofs, refresh stats root and returns the exact updated size.
    REFRESH_STAT_CALLS.with(|c| c.set(0));
    let updated = dirty_pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(REFRESH_STAT_CALLS.with(std::cell::Cell::get), 1);
    assert_eq!(updated, walk(&root).bytes);

    // 3. Settled::snapshot also skips identity(path) on stale entries while staging dirty refresh.
    assert!(settled.settle(root.clone(), updated, dirty_pins));
    std::fs::write(root.join("dir-1/file"), "stale-before-snapshot").unwrap();
    let wait_end = Instant::now() + Duration::from_secs(5);
    while settled.sizes.get(&root).is_some_and(|(_, p)| p.fresh()) {
        assert!(Instant::now() < wait_end, "watch never saw snapshot write");
        std::thread::sleep(Duration::from_millis(5));
    }
    crate::backend::dirsizewatch::IDENTITY_CALLS.with(|c| c.set(0));
    let known = settled.snapshot(d.path(), Default::default(), |_| false);
    assert!(!known.contains_key(&root));
    assert!(settled.take_dirty(&root).is_some());
    assert_eq!(
        crate::backend::dirsizewatch::IDENTITY_CALLS.with(std::cell::Cell::get),
        0,
        "stale Settled::snapshot must never call identity(path) on the loop thread"
    );
    assert_eq!(watch.held(), 0);
}
