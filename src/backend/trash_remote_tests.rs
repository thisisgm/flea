// Deterministic regression tests for remote Trash progress continuation and sshfs topdir Trash.
use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::topdirtrash;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        topdirtrash::test_set_mount_body(None);
        crate::backend::hometrash::set_test_trash_root(None);
        STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

fn timeout_output() -> std::process::Output {
    std::process::Output {
        status: std::process::ExitStatus::from_raw(124 << 8),
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

fn ok_output() -> std::process::Output {
    std::process::Output {
        status: std::process::ExitStatus::from_raw(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

#[test]
fn a_gio_chunk_that_times_out_after_moving_items_continues_to_finish_the_batch() {
    let _clean = Cleanup;
    let d = TestDir::new("trash-gio-progress");
    let paths: Vec<PathBuf> = (0..10).map(|n| d.file(&format!("f{n}.txt"), "x")).collect();
    let calls = Rc::new(AtomicUsize::new(0));
    let seen = Rc::clone(&calls);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            if args.contains(&"--list") {
                return Some(ok_output());
            }
            seen.fetch_add(1, Ordering::Relaxed);
            let items = &args[2..];
            // Simulate a slow mount: each call only finishes 2 items before the 10 s timeout fires.
            if items.len() > 2 {
                for p in &items[..2] {
                    std::fs::remove_file(p).unwrap();
                }
                Some(timeout_output())
            } else {
                for p in items {
                    std::fs::remove_file(p).unwrap();
                }
                Some(ok_output())
            }
        }));
    });
    let (ok, failed, reason) = trash_checked(&paths, None).expect("progress batch succeeds");
    assert_eq!((ok.len(), failed, reason.as_str()), (10, 0, ""));
    assert!(
        paths.iter().all(|p| p.symlink_metadata().is_err()),
        "every item moved"
    );
    assert!(
        calls.load(Ordering::Relaxed) >= 5,
        "continued across chunks after timeout with progress"
    );
}

#[test]
fn a_gio_chunk_that_times_out_with_no_progress_stops_the_batch_immediately() {
    let _clean = Cleanup;
    let d = TestDir::new("trash-gio-dead");
    let paths: Vec<PathBuf> = (0..TRASH_CHUNK * 2)
        .map(|n| d.file(&format!("f{n}.txt"), "x"))
        .collect();
    let calls = Rc::new(AtomicUsize::new(0));
    let seen = Rc::clone(&calls);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            if args.contains(&"--list") {
                return Some(ok_output());
            }
            seen.fetch_add(1, Ordering::Relaxed);
            Some(timeout_output())
        }));
    });
    let (ok, failed, reason) = trash_checked(&paths, None).expect("dead mount returns refusal");
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "stopped after one stalled chunk"
    );
    assert_eq!((ok.len(), failed), (0, TRASH_CHUNK * 2));
    assert_eq!(reason, "The Trash took too long to answer");
    assert!(
        paths.iter().all(|p| p.is_file()),
        "all items stayed in place"
    );
}

#[test]
fn adaptive_chunk_size_tracks_latency_and_clamps_to_bounds() {
    assert_eq!(
        gio_batch::next_chunk_size(1, Duration::from_millis(5)),
        TRASH_CHUNK
    );
    assert_eq!(
        gio_batch::next_chunk_size(1, Duration::from_millis(300)),
        13
    );
    assert_eq!(
        gio_batch::next_chunk_size(1, Duration::from_millis(1200)),
        3
    );
    assert_eq!(
        gio_batch::next_chunk_size(1, Duration::from_millis(5900)),
        1
    );
    assert_eq!(
        gio_batch::next_chunk_size(0, Duration::from_millis(1000)),
        1
    );
}

#[test]
fn a_stat_error_other_than_not_found_is_not_counted_as_gone() {
    let d = TestDir::new("trash-path-is-gone");
    let dir = d.dir("locked");
    let file = d.file("locked/a.txt", "keep");
    assert!(!gio_batch::path_is_gone(&file));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let gone = gio_batch::path_is_gone(&file);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!gone, "EACCES must never read as gone");
    std::fs::remove_file(&file).unwrap();
    assert!(gio_batch::path_is_gone(&file), "ENOENT reads as gone");
}

fn sshfs_body(mount: &Path, opts: &str) -> String {
    format!(
        "56 41 0:40 / {} {} - fuse.sshfs u@host:/srv {}\n",
        mount.display(),
        opts,
        opts
    )
}

#[test]
fn a_writable_sshfs_mount_trashes_and_restores_without_gio_while_passive_list_skips_it() {
    let _clean = Cleanup;
    let d = TestDir::new("trash-sshfs-topdir");
    let mnt = d.dir("mnt");
    d.dir("mnt/sub");
    d.dir("mnt/a");
    d.dir("mnt/b");
    topdirtrash::test_set_mount_body(Some(sshfs_body(&mnt, "rw")));
    assert!(
        topdirtrash::list().is_empty() && topdirtrash::roots().is_empty(),
        "passive discovery never opens sshfs mounts"
    );
    let mut items: Vec<PathBuf> = (0..10)
        .map(|n| d.file(&format!("mnt/sub/f{n}.txt"), &format!("body {n}")))
        .collect();
    let tree = d.dir("mnt/sub/tree");
    d.file("mnt/sub/tree/inner.txt", "nested");
    items.push(tree.clone());
    let dup_a = d.file("mnt/a/same.txt", "first");
    let dup_b = d.file("mnt/b/same.txt", "second");
    items.push(dup_a.clone());
    items.push(dup_b.clone());

    let gio_calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = Rc::clone(&gio_calls);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            seen.borrow_mut().push(args.join(" "));
            Some(ok_output())
        }));
    });
    test_reset_list_calls();
    let (ok, failed, reason) = trash_checked(&items, None).expect("sshfs batch succeeds");
    assert_eq!((ok.len(), failed, reason.as_str()), (13, 0, ""));
    assert!(
        gio_calls.borrow().is_empty(),
        "no gio spawns on writable sshfs: {:?}",
        gio_calls.borrow()
    );
    assert_eq!(test_list_calls(), 0, "no gio trash --list ran");
    assert!(
        topdirtrash::list().is_empty(),
        "passive topdirtrash::list still never probes sshfs"
    );

    let trash_dir = mnt.join(format!(
        ".Trash-{}",
        crate::backend::manifestdir::current_uid()
    ));
    let stored = |original: &Path| {
        let entry = ok.iter().find(|entry| entry.original == original).unwrap();
        topdirtrash::resolve(&entry.uri).unwrap().path
    };
    let key = stored(&items[0]);
    let record = crate::backend::hometrash::info_name(key.file_name().unwrap());
    let info = std::fs::read_to_string(trash_dir.join("info").join(record)).unwrap();
    assert!(info.starts_with("[Trash Info]\nPath=sub/f0.txt\nDeletionDate="));
    assert_eq!(std::fs::read_to_string(stored(&dup_a)).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(stored(&dup_b)).unwrap(), "second");
    assert!(stored(&tree).join("inner.txt").is_file());

    // Undo restores every file, folder tree, and colliding name directly via its topdir URI.
    for entry in &ok {
        restore(entry).expect("restore succeeds");
    }
    assert_eq!(std::fs::read_to_string(&dup_a).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(&dup_b).unwrap(), "second");
    assert_eq!(
        std::fs::read_to_string(tree.join("inner.txt")).unwrap(),
        "nested"
    );
}

#[test]
fn sshfs_topdir_respects_sticky_trash_refuses_symlinks_and_skips_read_only_mounts() {
    let _clean = Cleanup;
    let d = TestDir::new("trash-sshfs-rules");
    let mnt = d.dir("mnt");
    let admin = d.dir("mnt/.Trash");
    std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o1777)).unwrap();
    topdirtrash::test_set_mount_body(Some(sshfs_body(&mnt, "rw")));
    let f1 = d.file("mnt/a.txt", "one");
    let (ok, failed, _) = trash_checked(std::slice::from_ref(&f1), None).unwrap();
    assert_eq!((ok.len(), failed), (1, 0));
    let uid = crate::backend::manifestdir::current_uid();
    assert_eq!(topdirtrash::resolve(&ok[0].uri).unwrap().path.parent().unwrap(), mnt.join(format!(".Trash/{uid}/files")));

    // Non-sticky .Trash falls back to .Trash-UID.
    std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let f2 = d.file("mnt/b.txt", "two");
    let (ok, failed, _) = trash_checked(std::slice::from_ref(&f2), None).unwrap();
    assert_eq!((ok.len(), failed), (1, 0));
    assert_eq!(topdirtrash::resolve(&ok[0].uri).unwrap().path.parent().unwrap(), mnt.join(format!(".Trash-{uid}/files")));

    // Symlink .Trash-UID is never followed; falls back to gio.
    let mnt2 = d.dir("mnt2");
    let target = d.dir("elsewhere");
    std::os::unix::fs::symlink(&target, mnt2.join(format!(".Trash-{uid}"))).unwrap();
    topdirtrash::test_set_mount_body(Some(sshfs_body(&mnt2, "rw")));
    let f3 = d.file("mnt2/c.txt", "three");
    let calls = Rc::new(AtomicUsize::new(0));
    let seen = Rc::clone(&calls);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            if args.first() == Some(&"trash") && !args.contains(&"--list") {
                seen.fetch_add(1, Ordering::Relaxed);
                return Some(std::process::Output {
                    status: std::process::ExitStatus::from_raw(1 << 8),
                    stdout: Vec::new(),
                    stderr: b"gio: Unable to find or create trash directory\n".to_vec(),
                });
            }
            Some(ok_output())
        }));
    });
    let (ok, failed, reason) = trash_checked(std::slice::from_ref(&f3), None).unwrap();
    assert_eq!((ok.len(), failed), (0, 1));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "symlink Trash fell back to gio"
    );
    assert!(reason.contains("Unable to find or create trash directory"));
    assert!(f3.is_file(), "source stayed intact");
    assert!(std::fs::read_dir(&target).unwrap().next().is_none());

    // Read-only sshfs mount is not served by topdirtrash.
    topdirtrash::test_set_mount_body(Some(sshfs_body(&mnt2, "ro")));
    assert!(topdirtrash::Batch::read().remote_mount(&f3).is_none());
}

#[test]
fn sshfs_read_only_folder_refusal_leaves_zero_orphan_hardlinks_or_trashinfo() {
    use std::os::unix::fs::MetadataExt;
    let _clean = Cleanup;
    let d = TestDir::new("trash-sshfs-ro-dir");
    let mnt = d.dir("mnt");
    let locked = d.dir("mnt/locked");
    let file = d.file("mnt/locked/owned.txt", "keep me");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    topdirtrash::test_set_mount_body(Some(sshfs_body(&mnt, "rw")));
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            if args.contains(&"--list") { return Some(ok_output()); }
            Some(std::process::Output {
                status: std::process::ExitStatus::from_raw(1 << 8),
                stdout: Vec::new(),
                stderr: b"gio: Permission denied\n".to_vec(),
            })
        }));
    });
    struct Unlock(PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            crate::backend::renamecompat::test_force_fallback(false);
        }
    }
    let _unlock = Unlock(locked.clone());
    for _ in 0..3 {
        crate::backend::renamecompat::test_force_fallback(true);
        let (ok, failed, reason) = trash_checked(std::slice::from_ref(&file), None).unwrap();
        assert_eq!((ok.len(), failed), (0, 1));
        assert!(reason.contains("Permission denied"), "{reason}");
    }
    let uid = crate::backend::manifestdir::current_uid();
    let trash_dir = mnt.join(format!(".Trash-{uid}"));
    assert_eq!(std::fs::read_dir(trash_dir.join("files")).unwrap().count(), 0, "no orphan hard links in files/");
    assert_eq!(std::fs::read_dir(trash_dir.join("info")).unwrap().count(), 0, "no orphan .trashinfo records");
    assert_eq!(file.symlink_metadata().unwrap().nlink(), 1, "original hard link count stayed 1");
}

#[test]
fn sshfs_mount_is_purely_lexical_and_nfs_skips_hometrash_and_topdir() {
    let _clean = Cleanup;
    let d = TestDir::new("trash-lexical-nfs");
    let trash_root = d.dir("home-trash");
    d.dir("home-trash/files");
    d.dir("home-trash/info");
    crate::backend::hometrash::set_test_trash_root(Some(trash_root));
    let body = "50 22 0:91 / /nonexistent-sshfs-mount rw - fuse.sshfs user@host:/ rw\n51 22 0:92 / /mnt/nfs rw - nfs4 srv:/export rw\n";
    topdirtrash::test_set_mount_body(Some(body.to_string()));
    let batch = topdirtrash::Batch::read();
    assert_eq!(
        batch.remote_mount(Path::new("/nonexistent-sshfs-mount/sub/file.txt")),
        Some(PathBuf::from("/nonexistent-sshfs-mount")),
        "sshfs_mount classifies nonexistent path lexically with zero syscalls"
    );
    let nfs_file = d.file("nfs-probe.txt", "data");
    let nfs_body = format!("51 22 0:92 / {} rw - nfs4 srv:/export rw\n", d.path().display());
    topdirtrash::test_set_mount_body(Some(nfs_body.clone()));
    let mut nfs_batch = topdirtrash::Batch::read();
    assert!(!topdirtrash::renames_to_topdir(&mut nfs_batch, &nfs_file), "nfs mount skips local topdir");
    let nfs_table = crate::backend::mountinfo::MountTable::parse(&nfs_body);
    let (nfs_mount, nfs_remote) = nfs_table.classify_io(&nfs_file);
    assert!(!can_direct_trash(&mut nfs_batch, &nfs_file, (&nfs_mount, nfs_remote), (false, Some(Path::new("/")))), "nfs mount skips both hometrash and topdir");
    let _ = batch.remote_mount(&nfs_file);
}

#[test]
fn late_sshfs_trash_completion_lands_in_undo_journal_and_restores() {
    let _clean = Cleanup;
    let d = TestDir::new("trash-sshfs-late-land");
    let mnt = d.dir("mnt");
    let file = d.file("mnt/late.txt", "recovered");
    topdirtrash::test_set_mount_body(Some(sshfs_body(&mnt, "rw")));
    let (ok, failed, _) = trash_checked(std::slice::from_ref(&file), None).unwrap();
    assert_eq!((ok.len(), failed), (1, 0));
    assert!(!file.exists());
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ops = crate::backend::opsdispatch::Ops::new(tx);
    let mut out = Vec::new();
    let entry = crate::backend::undo::Entry {
        op: "trash".to_string(),
        steps: vec![crate::backend::undo::Step::Trashed(ok[0].clone())],
    };
    crate::backend::renamework::test_request(&mut out, &mut ops, |out, ops| {
        crate::backend::trashland::land(
            out,
            ops,
            crate::backend::opsreq::OpMsg::Trashed {
                id: 0,
                request: 0,
                ok: 1,
                failed: 0,
                entry,
                reason: String::new(),
                announced: true,
            },
        );
        Vec::new()
    });
    assert!(out.is_empty(), "late push writes no duplicate wire line");
    let mut undo_out = Vec::new();
    crate::backend::opsdispatch::do_undo(&mut undo_out, &mut ops);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "recovered");
}
