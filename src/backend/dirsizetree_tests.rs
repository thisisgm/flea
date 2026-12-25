// Edge-case and open-count tests for incremental dirty-folder refresh.
use super::*;
use crate::backend::dirsize::walk;
use crate::backend::dirsizewatch::{lock, walk_watched, Pins};
use crate::backend::inotifyburst::each_event;
use crate::backend::testdir::TestDir;
use crate::backend::watch::{BUF, IN_CLOEXEC, IN_ONLYDIR};
use std::ffi::{c_void, CString};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const IN_OPEN: u32 = 0x20;
const IN_NONBLOCK: c_int = 0x800;

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const std::ffi::c_char, mask: u32) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
}

struct Opens(OwnedFd);

impl Opens {
    fn watch(dirs: &[PathBuf]) -> Self {
        let fd = unsafe { inotify_init1(IN_CLOEXEC | IN_NONBLOCK) };
        assert!(fd >= 0);
        for dir in dirs {
            let path = CString::new(dir.as_os_str().as_encoded_bytes()).unwrap();
            assert!(unsafe { inotify_add_watch(fd, path.as_ptr(), IN_OPEN | IN_ONLYDIR) } >= 0);
        }
        Self(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn take(&self) -> usize {
        let mut buf = [0u8; BUF];
        let mut opened = std::collections::HashSet::new();
        loop {
            let n = unsafe { read(self.0.as_raw_fd(), buf.as_mut_ptr() as *mut c_void, BUF) };
            if n <= 0 {
                return opened.len();
            }
            each_event(&buf[..n as usize], |wd, _| {
                opened.insert(wd);
            });
        }
    }
}

fn wait_dirty(pins: &Pins) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while pins.fresh() {
        assert!(Instant::now() < deadline, "watch never saw change");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn make_tree(d: &TestDir, count: usize) -> (PathBuf, Vec<PathBuf>) {
    let root = d.dir("root");
    let mut dirs = vec![root.clone()];
    for i in 0..count {
        let sub = root.join(format!("dir-{i}"));
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("file"), "hello").unwrap();
        dirs.push(sub);
    }
    (root, dirs)
}

#[test]
fn deep_write_opens_only_the_dirty_folder_and_keeps_exact_size() {
    let d = TestDir::new("tree-deep-write");
    let (root, dirs) = make_tree(&d, 30);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let (size, mut pins) = walk_watched(&root, deadline, &|| false, &watch);
    assert!(!size.partial && pins.fresh());
    assert_eq!(watch.held(), 31);

    // Watch all 30 sibling subdirs; only the ancestor chain and the one dirty dir may open.
    let opens = Opens::watch(&dirs[1..]);
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(root.join("dir-7/file"))
        .unwrap();
    f.write_all(&vec![b'a'; 12_345]).unwrap();
    drop(f);
    wait_dirty(&pins);

    let never = || false;
    let updated = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(opens.take(), 1, "only dir-7 opened among all 30 siblings");
    assert_eq!(updated, walk(&root).bytes);
    assert!(pins.fresh());
    assert_eq!(watch.held(), 31);
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn nested_create_rename_and_delete_keep_exact_size_and_watch_count() {
    let d = TestDir::new("tree-mutations");
    let (root, _) = make_tree(&d, 10);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let (_, mut pins) = walk_watched(&root, deadline, &|| false, &watch);
    let never = || false;
    assert_eq!(watch.held(), 11);

    // Create a 3-level nested subtree inside dir-3.
    let leaf = root.join("dir-3/added/sub/leaf");
    std::fs::create_dir_all(&leaf).unwrap();
    std::fs::write(leaf.join("payload"), "1234567890").unwrap();
    wait_dirty(&pins);
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    assert_eq!(watch.held(), 14);
    assert!(pins.fresh());

    // Write inside the newly added leaf to prove it is watched.
    std::fs::write(leaf.join("payload"), "12345678901234567890").unwrap();
    wait_dirty(&pins);
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    assert_eq!(watch.held(), 14);

    // Rename added -> renamed; sub and leaf stay unwatched/unopened.
    let opens = Opens::watch(&[root.join("dir-3/added/sub"), leaf]);
    std::fs::rename(root.join("dir-3/added"), root.join("dir-3/renamed")).unwrap();
    wait_dirty(&pins);
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(
        opens.take(),
        0,
        "clean descendants of a renamed folder stay untouched"
    );
    assert_eq!(bytes, walk(&root).bytes);
    assert_eq!(watch.held(), 14);

    // Delete the entire renamed subtree and confirm its watches are released.
    std::fs::remove_dir_all(root.join("dir-3/renamed")).unwrap();
    // Wait until the pump thread has read the parent dir-3's IN_DELETE, not just the inner leaf's.
    let wait_end = Instant::now() + Duration::from_secs(5);
    while pins
        .tree
        .as_ref()
        .is_some_and(|tree| watch.collect_dirty(&tree.nodes, tree.checked_gen).1.len() < 4)
    {
        assert!(Instant::now() < wait_end, "watch never saw dir-3 delete");
        std::thread::sleep(Duration::from_millis(5));
    }
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    assert_eq!(watch.held(), 11);
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn directory_inode_growth_from_many_files_is_counted_to_the_byte() {
    let d = TestDir::new("tree-dir-growth");
    let (root, _) = make_tree(&d, 6);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let (_, mut pins) = walk_watched(&root, deadline, &|| false, &watch);
    let target = root.join("dir-2");
    for i in 0..300 {
        std::fs::write(target.join(format!("long-file-name-{i:04}.txt")), "x").unwrap();
    }
    wait_dirty(&pins);
    let never = || false;
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn hardlink_root_replace_overflow_and_stop_bail_out_without_leaking_watches() {
    let d = TestDir::new("tree-fallbacks");
    let (root, _) = make_tree(&d, 8);
    let outside = d.file("outside", "payload");
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;

    // 1. Hardlink created in a dirty folder forces fallback to full walk.
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    std::fs::hard_link(&outside, root.join("dir-1/link")).unwrap();
    wait_dirty(&pins);
    assert_eq!(pins.refresh(&root, Stop::Local(&never), ""), None);
    drop(pins);
    assert_eq!(watch.held(), 0);
    std::fs::remove_file(root.join("dir-1/link")).unwrap();

    // 2. Overflow marks every watch dirty and exceeds the dirty ratio, forcing fallback.
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    lock(&watch.0).all_changed();
    assert!(!pins.refreshable());
    assert_eq!(pins.refresh(&root, Stop::Local(&never), ""), None);
    drop(pins);
    assert_eq!(watch.held(), 0);

    // 3. Stop requested immediately bails out without leaking watches.
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    let stopped = || true;
    assert_eq!(pins.refresh(&root, Stop::Local(&stopped), ""), None);
    drop(pins);
    assert_eq!(watch.held(), 0);

    // 4. Root replaced by a different inode forces fallback.
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    std::fs::rename(&root, d.join("root.old")).unwrap();
    std::fs::create_dir(&root).unwrap();
    assert_eq!(pins.refresh(&root, Stop::Local(&never), ""), None);
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn cross_folder_move_within_watched_tree_keeps_exact_size_and_watch_count() {
    let d = TestDir::new("tree-cross-move");
    let (root, _) = make_tree(&d, 6);
    let moved = root.join("dir-1/moving/nested");
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::write(moved.join("data"), "abcdef").unwrap();
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);
    assert_eq!(watch.held(), 9);

    std::fs::rename(root.join("dir-1/moving"), root.join("dir-4/moving")).unwrap();
    std::fs::write(root.join("dir-4/moving/nested/data"), "abcdefghijkl").unwrap();
    wait_dirty(&pins);
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    assert_eq!(watch.held(), 9);
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn recent_ring_wraparound_still_finds_the_dirty_folder_cleanly() {
    let d = TestDir::new("tree-ring-wrap");
    let (root, _) = make_tree(&d, 8);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);

    // Write inside dir-2, then simulate >256 unrelated events so recent_since returns None.
    std::fs::write(root.join("dir-2/file"), "wrapped-ring-payload").unwrap();
    wait_dirty(&pins);
    {
        let mut inner = lock(&watch.0);
        inner.generation = inner.generation.wrapping_add(400);
    }
    assert!(!pins.fresh());
    let bytes = pins.refresh(&root, Stop::Local(&never), "").unwrap();
    assert_eq!(bytes, walk(&root).bytes);
    assert!(pins.fresh());
    drop(pins);
    assert_eq!(watch.held(), 0);
}

#[test]
fn add_subtree_reads_folder_size_after_arming_not_parent_scan() {
    let d = TestDir::new("tree-new-dir-growth");
    let (root, _) = make_tree(&d, 4);
    let watch = TreeWatch::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let never = || false;
    let (_, mut pins) = walk_watched(&root, deadline, &never, &watch);

    // Create the new folder empty and capture the parent scan BEFORE it grows.
    let fresh = root.join("dir-0/grown");
    std::fs::create_dir(&fresh).unwrap();
    let parent_meta = stat::at(&root.join("dir-0")).unwrap();
    let parent_fd = stat::open_same(&root.join("dir-0"), parent_meta.identity()).unwrap();
    let mut buf = [0u8; 32 * 1024];
    let tree = pins.tree.as_mut().unwrap();
    let parent_scan =
        scan::scan_dir(&parent_fd, tree.dev, tree.mount, Stop::Local(&never), &mut buf).unwrap();
    let (child_ino, stale_parent_size) = parent_scan
        .dirs
        .iter()
        .find_map(|(range, ino, size)| {
            (&parent_scan.names[range.clone()] == b"grown\0").then_some((*ino, *size))
        })
        .expect("parent scan saw grown before growth");

    // Grow the folder in the gap after parent scan and before add_subtree arms its watch.
    for i in 0..300 {
        std::fs::write(fresh.join(format!("long-entry-name-{i:04}.dat")), "x").unwrap();
    }
    let grown_meta = stat::at(&fresh).unwrap();
    assert!(
        grown_meta.size > stale_parent_size,
        "folder inode must grow past parent scan size ({} -> {})",
        stale_parent_size,
        grown_meta.size
    );

    let parent_idx = tree
        .nodes
        .iter()
        .position(|node| node.ino == parent_meta.ino)
        .unwrap();
    let added = tree
        .add_subtree(
            scan::SubtreeRoot {
                parent_dir: &parent_fd,
                parent_idx: parent_idx as u32,
                name_nul: b"grown\0",
                ino: child_ino,
            },
            Stop::Local(&never),
            &watch,
            &mut buf,
        )
        .unwrap();
    assert_eq!(
        tree.nodes[added as usize].self_bytes, grown_meta.size,
        "new folder self_bytes must come from post-arm stat::of, not stale parent scan"
    );
    assert!(
        tree.nodes[added as usize].self_bytes > stale_parent_size,
        "stored size must exceed pre-growth parent scan size"
    );
    assert_eq!(tree.nodes[added as usize].files_bytes, 300);
    drop(pins);
    assert_eq!(watch.held(), 0);
}
