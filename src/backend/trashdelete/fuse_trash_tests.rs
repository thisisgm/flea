use super::*;
use crate::backend::testdir::TestDir;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

thread_local! {
    static RENUMBER: Cell<bool> = const { Cell::new(false) };
    static ALTERNATE: Cell<Option<(u64, bool)>> = const { Cell::new(None) };
    static DIRECTORY_SWAP: RefCell<Option<(u64, PathBuf, PathBuf)>> = const { RefCell::new(None) };
    static INTERRUPT_RESTORE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static SWAP: RefCell<Option<Swap>> = const { RefCell::new(None) };
}

struct Swap {
    name: &'static str,
    replacement: PathBuf,
    saved: PathBuf,
    skip_reads: usize,
}

pub(super) fn directory_stat(mut value: Identity) -> Identity {
    DIRECTORY_SWAP.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(ino, _, _)| value.ino == *ino) {
            let (_, path, replacement) = slot.take().unwrap();
            let root = replacement.parent().unwrap();
            assert!(root.join(".flea-test-sandbox").is_file() && path.starts_with(root));
            std::fs::rename(&path, root.join("saved")).unwrap();
            std::fs::rename(replacement, &path).unwrap();
        }
    });
    ALTERNATE.with(|state| {
        if let Some((ino, next)) = state.get()
            && value.ino == ino
        {
            state.set(Some((ino, !next)));
            if next {
                value.ino ^= 1 << 62;
            }
        }
    });
    value
}

pub(super) fn staged(path: &Path, result: std::io::Result<Identity>) -> std::io::Result<Identity> {
    let renumber = RENUMBER.get();
    if !renumber && !claim_tests::simulated_fuse() {
        return result;
    }
    let Ok(mut value) = result else {
        return result;
    };
    let absolute = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !absolute
        .components()
        .any(|part| part.as_os_str().as_bytes().starts_with(b".flea-delete-"))
    {
        return Ok(value);
    }
    if absolute.file_name() == Some(OsStr::new("metadata"))
        && INTERRUPT_RESTORE.with(|slot| {
            let mut slot = slot.borrow_mut();
            slot.as_ref().is_some_and(|path| path.exists()) && slot.take().is_some()
        })
    {
        panic!("interrupted after the restore move");
    }
    let target = SWAP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let swap = slot.as_mut()?;
        if absolute.file_name() != Some(OsStr::new(swap.name)) {
            return None;
        }
        if swap.skip_reads == 0 {
            return slot.take();
        }
        swap.skip_reads -= 1;
        None
    });
    if let Some(swap) = target {
        let root = swap.saved.parent().unwrap();
        assert!(root.join(".flea-test-sandbox").is_file() && absolute.starts_with(root));
        std::fs::hard_link(&absolute, swap.saved).unwrap();
        std::fs::rename(swap.replacement, &absolute).unwrap();
        let replacement = Identity::of(&absolute.symlink_metadata().unwrap());
        if claim_tests::simulated_fuse() {
            assert_eq!(replacement, value);
        }
        value = replacement;
    }
    if renumber
        && absolute
            .file_name()
            .is_some_and(|name| !name.as_bytes().starts_with(b".flea-delete-"))
    {
        value.ino ^= 1 << 63;
    }
    Ok(value)
}

struct Stage;
impl Stage {
    fn on() -> Self {
        RENUMBER.set(true);
        Self
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        RENUMBER.set(false);
        ALTERNATE.set(None);
        SWAP.with(|slot| *slot.borrow_mut() = None);
        DIRECTORY_SWAP.with(|slot| *slot.borrow_mut() = None);
        INTERRUPT_RESTORE.with(|slot| *slot.borrow_mut() = None);
    }
}

pub(super) fn fixture(d: &TestDir, name: &str, shape: &str) -> (Reviewed, PathBuf) {
    let original = d.join(&format!("original/{name}"));
    d.dir("files");
    d.dir("info");
    let path = match shape {
        "file" => d.file(&format!("files/{name}"), "payload"),
        "empty" => d.dir(&format!("files/{name}")),
        "nested" => {
            d.dir(&format!("files/{name}/sub"));
            d.file(&format!("files/{name}/sub/a.txt"), "payload");
            d.join(&format!("files/{name}"))
        }
        _ => panic!("unknown fixture shape"),
    };
    d.file(
        &format!("info/{name}.trashinfo"),
        &format!(
            "[Trash Info]\nPath={}\nDeletionDate=2026-12-29T12:00:00\n",
            original.display()
        ),
    );
    let id = identity(&path).unwrap();
    let item = Reviewed::inspect(path, &format!("l{}:{}", id.dev, id.ino)).unwrap();
    (item, original)
}

fn snapshot(d: &TestDir, item: &mut Reviewed) {
    let mut manifest = Manifest::new(d.path()).unwrap();
    item.snapshot(&mut manifest, d.path(), &Cancellation::default())
        .unwrap();
    *item = Reviewed::from_saved(&item.saved().unwrap(), &manifest).unwrap();
}

fn assert_clean(d: &TestDir) {
    for name in ["files", "info", "recovery"] {
        assert_eq!(std::fs::read_dir(d.join(name)).unwrap().count(), 0, "{name}");
    }
}

fn delete(shape: &str, count: usize) {
    let d = TestDir::new("trash-fuse-delete");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", shape);
    snapshot(&d, &mut item);
    let mut removed = 0;
    item.delete_cancellable(&d.join("recovery"), &Cancellation::default(), || removed += 1)
        .unwrap();
    assert_eq!(removed, count);
    assert_clean(&d);
}

#[test]
fn fuse_trash_delete_file() {
    delete("file", 1);
}

#[test]
fn fuse_trash_delete_empty_folder() {
    delete("empty", 1);
}

#[test]
fn fuse_trash_delete_nested_folder() {
    delete("nested", 3);
}

fn restore(shape: &str) {
    let d = TestDir::new("trash-fuse-restore");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (item, original) = fixture(&d, "item", shape);
    item.restore(&original, &d.join("recovery")).unwrap();
    let file = if shape == "file" {
        original
    } else {
        original.join("sub/a.txt")
    };
    assert_eq!(std::fs::read_to_string(file).unwrap(), "payload");
    assert_clean(&d);
}

#[test]
fn fuse_trash_restore_file() {
    restore("file");
}

#[test]
fn fuse_trash_restore_folder() {
    restore("nested");
}

#[test]
fn fuse_trash_restore_batch() {
    let d = TestDir::new("trash-fuse-restore-batch");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (file, dest_file) = fixture(&d, "file", "file");
    let (folder, dest_folder) = fixture(&d, "folder", "nested");
    for result in restore_many(&[(&file, &dest_file), (&folder, &dest_folder)], &d.join("recovery")) {
        result.unwrap();
    }
    assert_eq!(std::fs::read_to_string(dest_file).unwrap(), "payload");
    assert_eq!(std::fs::read_to_string(dest_folder.join("sub/a.txt")).unwrap(), "payload");
    assert_clean(&d);
}

#[test]
fn fuse_trash_review_alternating_folder_inode() {
    let d = TestDir::new("trash-fuse-alternate");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", "nested");
    ALTERNATE.set(Some((item.payload.ino, true)));
    snapshot(&d, &mut item);
    assert!(item.contents_unchanged(&Cancellation::default()).unwrap());
    item.delete_cancellable(&d.join("recovery"), &Cancellation::default(), || {})
        .unwrap();
    assert_clean(&d);
}

#[test]
fn fuse_trash_cancel_nested_delete_keeps_survivors_paired() {
    let d = TestDir::new("trash-fuse-cancel");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", "nested");
    snapshot(&d, &mut item);
    let flag = Arc::new(AtomicBool::new(false));
    let mut removed = 0;
    let result = item.delete_cancellable(&d.join("recovery"), &Cancellation::operation(flag.clone()), || {
        removed += 1;
        flag.store(true, Ordering::Relaxed);
    });
    assert!(result.is_err());
    assert_eq!(removed, 1);
    assert!(item.path.join("sub").is_dir() && item.info.is_file());
    assert!(!item.path.join("sub/a.txt").exists());
    assert_eq!(std::fs::read_dir(d.join("files")).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}

pub(super) fn replace_bytes(d: &TestDir, source: &Path) -> (PathBuf, Vec<u8>) {
    let saved = source.symlink_metadata().unwrap();
    let original = std::fs::read_to_string(source).unwrap();
    let content = if source.extension() == Some(OsStr::new("trashinfo")) {
        // Keep the same valid restore destination so parsing cannot mask a failed inode guard.
        original.replacen("12:00:00", "12:01:00", 1)
    } else {
        "Z".repeat(original.len())
    };
    assert_ne!(content, original);
    let replacement = d.file("replacement", &content);
    let handle = File::open(&replacement).unwrap();
    handle
        .set_permissions(std::fs::Permissions::from_mode(saved.mode()))
        .unwrap();
    handle.set_modified(saved.modified().unwrap()).unwrap();
    let fake = identity(&replacement).unwrap();
    let real = Identity::of(&saved);
    assert_ne!(handle.metadata().unwrap().ino(), saved.ino());
    assert_eq!(Identity { ino: real.ino, ..fake }, real);
    (replacement, content.into_bytes())
}

#[test]
fn fuse_trash_same_metadata_replacements_are_refused() {
    for target in ["payload", "metadata"] {
        for after_claim in [false, true] {
            let d = TestDir::new("trash-fuse-replace");
            let _mode = directory_tests::Mode::start(true, false);
            let _stage = Stage::on();
            let (item, original) = fixture(&d, "item", "file");
            let source = if target == "payload" { &item.path } else { &item.info };
            let (replacement, bytes) = replace_bytes(&d, source);
            let saved = d.join("saved");
            if after_claim {
                SWAP.with(|slot| *slot.borrow_mut() = Some(Swap {
                    name: target,
                    replacement,
                    saved: saved.clone(),
                    skip_reads: 0,
                }));
                assert!(item.restore(&original, &d.join("recovery")).is_err());
                assert!(SWAP.with(|slot| slot.borrow().is_none()));
            } else {
                assert!(item.restore_after(&original, &d.join("recovery"), || {
                    std::fs::rename(source, &saved).unwrap();
                    std::fs::rename(replacement, source).unwrap();
                }).is_err());
            }
            assert!(!original.exists());
            assert_eq!(std::fs::read(source).unwrap(), bytes, "{target}, staged {after_claim}");
            assert_ne!(std::fs::read(saved).unwrap(), bytes);
        }
    }
}

#[test]
fn fuse_trash_replaced_folder_is_refused_before_restore() {
    let d = TestDir::new("trash-fuse-directory-replace");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (item, original) = fixture(&d, "item", "empty");
    let replacement = d.dir("replacement");
    File::open(&replacement)
        .unwrap()
        .set_modified(item.path.metadata().unwrap().modified().unwrap())
        .unwrap();
    let before = identity(&replacement).unwrap();
    assert_eq!((before.dev, before.mode), (item.payload.dev, item.payload.mode));
    assert_ne!(before.ino, item.payload.ino);
    assert!(item.restore_after(&original, &d.join("recovery"), || {
        std::fs::rename(&item.path, d.join("saved")).unwrap();
        std::fs::rename(replacement, &item.path).unwrap();
    }).is_err());
    assert!(!original.exists());
    assert_eq!(identity(&item.path).unwrap().ino, before.ino);
    assert!(item.info.is_file());
}

#[test]
fn fuse_trash_renumbering_without_fuse_is_refused() {
    let d = TestDir::new("trash-non-fuse-renumber");
    let _stage = Stage::on();
    let (item, original) = fixture(&d, "item", "file");
    assert!(item.restore(&original, &d.join("recovery")).is_err());
    assert!(!original.exists());
    assert_eq!(std::fs::read_to_string(item.path).unwrap(), "payload");
    assert!(item.info.is_file());
}

#[test]
fn fuse_trash_replaced_folder_is_refused_during_review() {
    let d = TestDir::new("trash-fuse-directory-review-swap");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", "empty");
    let replacement = d.dir("replacement");
    File::open(&replacement)
        .unwrap()
        .set_modified(item.path.metadata().unwrap().modified().unwrap())
        .unwrap();
    let before = identity(&replacement).unwrap();
    assert_eq!((before.dev, before.mode), (item.payload.dev, item.payload.mode));
    assert_ne!(before.ino, item.payload.ino);
    DIRECTORY_SWAP.with(|slot| {
        *slot.borrow_mut() = Some((item.payload.ino, item.path.clone(), replacement));
    });
    let mut manifest = Manifest::new(d.path()).unwrap();
    assert!(
        item.snapshot(&mut manifest, d.path(), &Cancellation::default())
            .is_err()
    );
    assert!(DIRECTORY_SWAP.with(|slot| slot.borrow().is_none()));
    assert_eq!(identity(&item.path).unwrap().ino, before.ino);
}

#[path = "fuse_trash_replay_tests.rs"]
mod replay;

#[path = "fuse_trash_r2_tests.rs"]
mod r2;

#[path = "fuse_trash_r3_tests.rs"]
mod r3;

#[path = "replay_in_place_tests.rs"]
mod replay_in_place;
