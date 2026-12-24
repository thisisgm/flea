// corner: these run as a plain user, where a folder without its owner write bit refuses every rename in or out of it.
use super::*;
use crate::backend::testdir::TestDir;
use std::cell::{Cell, RefCell};

const WRITABLE: u32 = 0o755;
const READ_ONLY: u32 = 0o555;

thread_local! {
    static CRASH: Cell<Option<usize>> = const { Cell::new(None) };
    static LOOKUPS: Cell<usize> = const { Cell::new(0) };
    static OUTSIDE: Cell<bool> = const { Cell::new(false) };
    static IN_SYNC: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}
// Every step of a lend passes here: marked, lent, moved, put back. The chosen one stops the process.
pub(super) fn crash_point() {
    let Some(left) = CRASH.with(Cell::get) else {
        return;
    };
    CRASH.with(|value| value.set(left.checked_sub(1)));
    assert!(left > 0, "stopped inside a lend");
}
// Runs once, after a marker is synced and before its folder is lent the bit.
pub(super) fn marker_synced() {
    if let Some(change) = IN_SYNC.with(|value| value.borrow_mut().take()) {
        change();
    }
}
fn while_marker_syncs(change: impl FnOnce() + 'static) {
    IN_SYNC.with(|value| *value.borrow_mut() = Some(Box::new(change)));
}
pub(super) fn looked_up() {
    LOOKUPS.with(|count| count.set(count.get() + 1));
}
pub(super) fn outside_every_group() -> bool {
    OUTSIDE.with(Cell::get)
}

fn mode(path: &Path) -> u32 {
    path.symlink_metadata().unwrap().mode() & PERMISSIONS
}
fn set(path: &Path, mode: u32) {
    std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}
// A chmod moves the change time even when the mode comes back, so an untouched folder keeps both.
fn touched(path: &Path) -> (u32, i64, i64) {
    let meta = path.symlink_metadata().unwrap();
    (meta.mode(), meta.ctime(), meta.ctime_nsec())
}
fn empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).unwrap().next().is_none()
}
// The Trash item `files/item` with its record, holding one file for each name.
fn item(d: &TestDir, files: &[&str]) -> PathBuf {
    d.dir("info");
    d.dir("recovery");
    d.file("info/item.trashinfo", "[Trash Info]\nPath=/original\n");
    let root = d.dir("files/item");
    for name in files {
        d.dir(
            Path::new("files/item")
                .join(name)
                .parent()
                .unwrap()
                .to_str()
                .unwrap(),
        );
        d.file(&format!("files/item/{name}"), "payload");
    }
    root
}
fn path_review(d: &TestDir, name: &str) -> PathReview {
    let mut manifest = Manifest::new(d.path()).unwrap();
    PathReview::prepare(
        d.join(name),
        &mut manifest,
        d.path(),
        &Cancellation::default(),
    )
    .unwrap()
    .0
}
fn prepare(d: &TestDir) -> Result<Reviewed, Refusal> {
    let path = d.join("files/item");
    let meta = path.symlink_metadata().unwrap();
    let mut reviewed = Reviewed::inspect(path, &format!("l{}:{}", meta.dev(), meta.ino()))?;
    reviewed.snapshot(
        &mut Manifest::new(d.path()).unwrap(),
        d.path(),
        &Cancellation::default(),
    )?;
    Ok(reviewed)
}
fn assert_deleted(d: &TestDir) {
    prepare(d).unwrap().delete(&d.join("recovery")).unwrap();
    for folder in ["files", "info", "recovery"] {
        assert!(empty(&d.join(folder)), "{folder} still holds something");
    }
}

#[test]
fn a_trashed_folder_with_a_read_only_subfolder_is_deleted() {
    let d = TestDir::new("lend-878");
    let root = item(&d, &["sub/f", "sub/locked"]);
    set(&root.join("sub/f"), 0o644);
    set(&root.join("sub/locked"), 0o444);
    set(&root.join("sub"), READ_ONLY);
    assert_deleted(&d);
}

#[test]
fn nested_read_only_folders_are_deleted() {
    let d = TestDir::new("lend-nested");
    let root = item(&d, &["a/one", "a/b/two", "a/b/c/three", "beside/four"]);
    std::fs::create_dir(root.join("a/b/empty")).unwrap();
    for name in ["a/b/empty", "a/b/c", "a/b", "a"] {
        set(&root.join(name), READ_ONLY);
    }
    assert_deleted(&d);
}

#[test]
fn a_read_only_item_is_deleted_with_what_it_holds() {
    let d = TestDir::new("lend-root");
    let root = item(&d, &["file", "sub/deep/file"]);
    for path in [root.join("sub"), root] {
        set(&path, READ_ONLY);
    }
    assert_deleted(&d);
}

#[test]
fn an_owner_only_read_only_folder_is_deleted() {
    let d = TestDir::new("lend-0500");
    let root = item(&d, &["sub/file"]);
    set(&root.join("sub"), 0o500);
    assert_deleted(&d);
}

// The review shows a person what will go, so contents it cannot read refuse it, and it changes no mode to look.
#[test]
fn a_folder_its_owner_cannot_read_or_enter_refuses_the_review_untouched() {
    for (locked, bits) in [("sub", 0o400), ("sub", 0o000), ("", 0o400), ("", 0o000)] {
        let d = TestDir::new("lend-unreadable");
        let path = item(&d, &["sub/file"]).join(locked);
        set(&path, bits);
        let before = touched(&path);
        let refused = prepare(&d).unwrap_err();
        assert_eq!(refused.outcome(), &Outcome::Changed, "{locked} {bits:o}");
        assert!(
            refused
                .detail()
                .to_lowercase()
                .contains("permission denied"),
            "{refused:?}"
        );
        assert_eq!(touched(&path), before, "{locked} {bits:o}");
        set(&path, WRITABLE);
        assert!(d.join("files/item/sub/file").is_file());
        assert_deleted(&d);
    }
}

#[test]
fn a_link_in_a_read_only_folder_goes_and_what_it_names_is_untouched() {
    let d = TestDir::new("lend-link");
    let root = item(&d, &["sub/file"]);
    let outside = d.dir("outside");
    let kept = d.file("outside/kept", "keep");
    set(&outside, READ_ONLY);
    std::os::unix::fs::symlink(&outside, root.join("sub/to-folder")).unwrap();
    std::os::unix::fs::symlink(&kept, root.join("sub/to-file")).unwrap();
    set(&root.join("sub"), READ_ONLY);
    let before = (touched(&outside), touched(&kept));
    assert_deleted(&d);
    assert_eq!((touched(&outside), touched(&kept)), before);
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "keep");
}

#[test]
fn an_ordinary_path_with_read_only_folders_is_deleted() {
    let d = TestDir::new("lend-path");
    let root = d.dir("selected");
    d.dir("selected/sub");
    d.file("selected/sub/file", "payload");
    for path in [root.join("sub"), root.clone()] {
        set(&path, READ_ONLY);
    }
    path_review(&d, "selected")
        .delete(&d.dir("recovery"))
        .unwrap();
    assert!(!root.exists() && empty(&d.join("recovery")));
}

#[test]
fn a_cancelled_delete_returns_the_rest_with_every_reviewed_mode() {
    let d = TestDir::new("lend-cancel");
    let root = item(&d, &["sub/a", "sub/b"]);
    for path in [root.join("sub"), root.clone()] {
        set(&path, READ_ONLY);
    }
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let refused = prepare(&d)
        .unwrap()
        .delete_cancellable(
            &d.join("recovery"),
            &Cancellation::operation(flag.clone()),
            || flag.store(true, Ordering::Relaxed),
        )
        .unwrap_err();
    assert_eq!(refused.outcome(), &Outcome::Partial(Op::Delete));
    assert_eq!(
        (mode(&root), mode(&root.join("sub"))),
        (READ_ONLY, READ_ONLY)
    );
    assert_eq!(std::fs::read_dir(root.join("sub")).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(d.join("files")).unwrap().count(), 1);
    assert!(d.join("info/item.trashinfo").is_file() && empty(&d.join("recovery")));
    assert_deleted(&d);
}

#[test]
fn an_arrival_in_a_read_only_folder_survives_with_its_folder() {
    let d = TestDir::new("lend-arrival");
    let root = item(&d, &["sub/file"]);
    let sub = root.join("sub");
    set(&sub, READ_ONLY);
    let refused = prepare(&d)
        .unwrap()
        .delete_after(&d.join("recovery"), || {
            set(&sub, WRITABLE);
            std::fs::write(sub.join("arrival"), "keep").unwrap();
            set(&sub, READ_ONLY);
        })
        .unwrap_err();
    assert_eq!(refused.outcome(), &Outcome::NothingDeleted);
    assert_eq!(
        std::fs::read_to_string(sub.join("arrival")).unwrap(),
        "keep"
    );
    assert_eq!(
        std::fs::read_to_string(sub.join("file")).unwrap(),
        "payload"
    );
    assert_eq!(mode(&sub), READ_ONLY);
}

#[path = "lend_bits_tests.rs"]
mod bits;
#[path = "lend_flush_tests.rs"]
pub(super) mod flush;
#[path = "lend_recovery_tests.rs"]
mod recovery;
