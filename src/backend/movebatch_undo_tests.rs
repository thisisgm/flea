// Regression and safety tests for batched cross-device move undos.
use super::*;
use crate::backend::collide::Policy;
use crate::backend::durable;
use crate::backend::movebatch::{ForceCopyGuard, BOTH_KEPT, SYNCFS_MIN};
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal, Step};
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc::channel;

const EIO: i32 = 5;

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        durable::test_reset();
    }
}

fn make_moved_steps(src: &Path, dst: &Path, n: usize) -> Vec<Step> {
    let mut steps = Vec::with_capacity(n);
    for i in 0..n {
        let p_from = src.join(format!("f{i:03}.txt"));
        let p_to = dst.join(format!("f{i:03}.txt"));
        std::fs::write(&p_to, format!("val-{i}")).unwrap();
        let id = ItemIdentity::inspect(&p_to).unwrap();
        steps.push(Step::Moved {
            from: p_from,
            to: p_to,
            before: id.clone(),
            after: id,
            rename_fat: false,
        });
    }
    steps
}

#[test]
fn undo_128_moved_files_uses_two_syncfs_and_zero_file_fsyncs() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-128");
    let src = d.dir("from");
    let dst = d.dir("to");
    let steps = make_moved_steps(&src, &dst, 128);
    let mut journal = Journal::new();
    journal.push(Entry { op: "move".to_string(), steps });
    durable::test_reset();
    journal.undo().expect("128-file cross-device undo succeeds");
    assert_eq!(durable::test_counts(), (0, 0), "no per-file fsync on fixed disk");
    assert_eq!(durable::test_syncfs_count(), 2, "two syncfs batches for 128 files");
    for i in 0..128 {
        assert!(!dst.join(format!("f{i:03}.txt")).exists());
        assert_eq!(
            std::fs::read_to_string(src.join(format!("f{i:03}.txt"))).unwrap(),
            format!("val-{i}")
        );
    }
}

#[test]
fn durable_undo_128_files_and_small_fixed_batches_avoid_syncfs() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-dur-small");
    let src = d.dir("from");
    let dst = d.dir("to");
    let steps = make_moved_steps(&src, &dst, 128);
    let mut journal = Journal::new();
    journal.push(Entry { op: "move".to_string(), steps });
    durable::test_reset();
    durable::test_mark_durable(&src);
    journal.undo().expect("durable undo succeeds");
    assert_eq!(durable::test_counts(), (128, 2), "128 file fsyncs + 2 batch dir fsyncs");

    // Below SYNCFS_MIN (1 and 10 files): per-file confirm and zero syncfs.
    for n in [1usize, 10] {
        durable::test_reset();
        let sn = d.dir(&format!("s{n}"));
        let tn = d.dir(&format!("t{n}"));
        let steps_n = make_moved_steps(&sn, &tn, n);
        let mut jn = Journal::new();
        jn.push(Entry { op: "move".to_string(), steps: steps_n });
        durable::test_reset();
        jn.undo().expect("small undo succeeds");
        assert_eq!(durable::test_counts(), (n, n), "n={n} syncs file + dir per item");
        assert_eq!(durable::test_syncfs_count(), 0, "n={n} avoids syncfs on busy disk");
    }
}

#[test]
fn undo_failed_confirm_keeps_every_source_whole_and_rolls_back_copies() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-confirm-fail");
    // Fail syncfs on a >= SYNCFS_MIN batch.
    let u_from = d.dir("u_from");
    let u_to = d.dir("u_to");
    let u_steps = make_moved_steps(&u_from, &u_to, SYNCFS_MIN);
    let mut journal = Journal::new();
    journal.push(Entry { op: "move".to_string(), steps: u_steps });
    durable::test_set_syncfs_errno(EIO);
    let u_err = journal.undo_with_progress(None).expect_err("failed confirm must fail undo");
    durable::test_set_syncfs_errno(0);
    assert!(u_err.error.msg.contains(RENAME_UNCONFIRMED), "got: {}", u_err.error.msg);
    assert!(u_err.progress.retry);
    for i in 0..SYNCFS_MIN {
        assert_eq!(
            std::fs::read_to_string(u_to.join(format!("f{i:03}.txt"))).unwrap(),
            format!("val-{i}")
        );
        assert!(!u_from.join(format!("f{i:03}.txt")).exists());
    }

    // Fail per-file confirm on a small (< SYNCFS_MIN) batch.
    let sf = d.dir("sf");
    let st = d.dir("st");
    let s_steps = make_moved_steps(&sf, &st, 4);
    let mut sj = Journal::new();
    sj.push(Entry { op: "move".to_string(), steps: s_steps });
    durable::test_set_fail_files(true);
    let s_err = sj.undo().expect_err("small batch failed confirm fails undo");
    durable::test_set_fail_files(false);
    assert!(s_err.msg.contains(RENAME_UNCONFIRMED), "got: {}", s_err.msg);
    for i in 0..4 {
        assert_eq!(std::fs::read_to_string(st.join(format!("f{i:03}.txt"))).unwrap(), format!("val-{i}"));
        assert!(!sf.join(format!("f{i:03}.txt")).exists());
    }
}

#[test]
fn undo_failed_confirm_with_a_copy_left_behind_is_unsafe_to_retry() {
    if crate::backend::manifestdir::current_uid() == 0 {
        return;
    }
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-confirm-cleanup-fail");
    let from = d.dir("from");
    d.dir("to");
    let source = d.file("to/file", "whole");
    let target = from.join("file");
    let id = ItemIdentity::inspect(&source).unwrap();
    let mut batch = UndoBatch::new();
    batch.move_step(&target, &source, &id, "", &mut |_, _| {}).unwrap();

    durable::test_set_fail_files(true);
    std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = batch.flush("", &mut |_, _| {});
    std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.unwrap_err().msg.contains("the new copy could not be removed"));
    assert!(!batch.retry_safe);
    assert_eq!(std::fs::read_to_string(source).unwrap(), "whole");
    assert_eq!(std::fs::read_to_string(target).unwrap(), "whole");
}

#[test]
fn undo_changed_source_during_batch_stays_whole() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-changed");
    let u_from = d.dir("uf");
    let _u_to = d.dir("ut");
    let t0 = d.file("ut/x.txt", "orig");
    let t1 = d.file("ut/y.txt", "stay");
    let id0 = ItemIdentity::inspect(&t0).unwrap();
    let id1 = ItemIdentity::inspect(&t1).unwrap();
    let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
    let mut ubatch = UndoBatch::new();
    let mut rebased = Vec::new();
    ubatch
        .move_step(&u_from.join("x.txt"), &t0, &id0, &mounts, &mut |a, b| rebased.push((a, b)))
        .unwrap();
    ubatch
        .move_step(&u_from.join("y.txt"), &t1, &id1, &mounts, &mut |a, b| rebased.push((a, b)))
        .unwrap();
    std::fs::write(&t0, "edited-during-undo").unwrap();
    let err = ubatch
        .flush(&mounts, &mut |a, b| rebased.push((a, b)))
        .expect_err("changed undo source must error");
    assert!(err.msg.contains(BOTH_KEPT), "got: {}", err.msg);
    assert_eq!(std::fs::read_to_string(&t0).unwrap(), "edited-during-undo");
    assert!(!t1.exists());
    assert_eq!(std::fs::read_to_string(u_from.join("y.txt")).unwrap(), "stay");
    assert_eq!(rebased.len(), 1);
}

#[test]
fn remote_source_undo_bypasses_batch_and_uses_rename_path() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-remote-src");
    let src = d.dir("local_orig");
    let remote = d.dir("sshfs_src");
    let steps = make_moved_steps(&src, &remote, 40);
    let body = format!("21 1 8:1 / {} rw - fuse.sshfs remote: rw\n", remote.display());
    let _guard = crate::backend::iomount::test_hold_body(body);
    let mut journal = Journal::new();
    journal.push(Entry { op: "move".to_string(), steps });
    durable::test_reset();
    journal.undo().expect("remote source undo succeeds via rename_path");
    // Unbatched rename_path on same fs takes direct renameat2 (0 syncfs, 0 copy).
    assert_eq!(durable::test_syncfs_count(), 0);
    assert_eq!(durable::test_counts(), (0, 0));
    for i in 0..40 {
        assert!(src.join(format!("f{i:03}.txt")).is_file());
        assert!(!remote.join(format!("f{i:03}.txt")).exists());
    }
}

#[test]
fn partial_batched_undo_failure_reports_moved_files_to_list_moved() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-partial-list");
    let src = d.dir("src");
    let dst = d.dir("dst");
    let moved = d.dir("moved");
    let shared_dir = d.dir("undo");
    std::fs::set_permissions(&shared_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut paths = Vec::with_capacity(520);
    for i in 0..520 {
        let p = src.join(format!("f{i:04}.txt"));
        std::fs::write(&p, format!("c-{i}")).unwrap();
        paths.push(p.to_string_lossy().into_owned());
    }
    let (tx, rx) = channel();
    run_transfer_checked(
        1, false, paths, dst.clone(), AtomicBool::new(false).into(), tx,
        TransferChecks { selection: None, destination: None, collision: Policy::default() },
    );
    let copy_entry = rx.iter().find_map(|m| match m {
        OpMsg::TransferDone { entry, .. } => Some(entry),
        _ => None,
    }).unwrap();

    // Test both local (in-memory) and shared journal paths when a batched undo fails halfway.
    for use_shared in [false, true] {
        let mut journal = Journal::new();
        if use_shared {
            journal.attach_test_shared(shared_dir.clone());
        }
        if !use_shared {
            journal.push(copy_entry.clone());
        } else {
            // Re-copy into a second destination for the shared-journal arm.
            let dst2 = d.dir("dst2");
            let paths2: Vec<String> = (0..520)
                .map(|i| src.join(format!("f{i:04}.txt")).to_string_lossy().into_owned())
                .collect();
            let (tx2, rx2) = channel();
            run_transfer_checked(
                2, false, paths2, dst2.clone(), AtomicBool::new(false).into(), tx2,
                TransferChecks { selection: None, destination: None, collision: Policy::default() },
            );
            let copy2 = rx2.iter().find_map(|m| match m {
                OpMsg::TransferDone { entry, .. } => Some(entry),
                _ => None,
            }).unwrap();
            journal.push(copy2);
            let moved2 = d.dir("moved2");
            let mut msteps = Vec::new();
            for i in 0..4 {
                let from = dst2.join(format!("f{i:04}.txt"));
                let to = moved2.join(format!("f{i:04}.txt"));
                let before = ItemIdentity::inspect(&from).unwrap();
                std::fs::rename(&from, &to).unwrap();
                msteps.push(crate::backend::undo::moved(&from, &to, before).unwrap());
            }
            // Replace f0000 at `to` so reverse order undoes f0003..f0001 via UndoBatch, then fails on f0000.
            std::fs::remove_file(moved2.join("f0000.txt")).unwrap();
            std::fs::write(moved2.join("f0000.txt"), "replaced").unwrap();
            journal.push(Entry { op: "move".into(), steps: msteps });
            journal.undo().expect_err("undo fails halfway on replaced f0000");
            // Restore f0000 manually so only f0001..f0003's list::moved rebasing is tested by copy undo.
            std::fs::remove_file(moved2.join("f0000.txt")).unwrap();
            assert!(dst2.join("f0001.txt").is_file() && dst2.join("f0002.txt").is_file() && dst2.join("f0003.txt").is_file());
            journal.undo().expect_err("f0000 is gone, so its second try is the last");
            // Copy undo removes f0001..f0003 ONLY if list::moved updated their new cross-disk inodes.
            let _ = journal.undo();
            for i in 1..4 {
                assert!(!dst2.join(format!("f{i:04}.txt")).exists(), "shared list::moved updated inode for f{i:04}");
            }
            continue;
        }
        // Local journal arm: move f0000..f0003, replace f0000, undo fails after staging f0003..f0001.
        let mut msteps = Vec::new();
        for i in 0..4 {
            let from = dst.join(format!("f{i:04}.txt"));
            let to = moved.join(format!("f{i:04}.txt"));
            let before = ItemIdentity::inspect(&from).unwrap();
            std::fs::rename(&from, &to).unwrap();
            msteps.push(crate::backend::undo::moved(&from, &to, before).unwrap());
        }
        std::fs::remove_file(moved.join("f0000.txt")).unwrap();
        std::fs::write(moved.join("f0000.txt"), "replaced").unwrap();
        journal.push(Entry { op: "move".into(), steps: msteps });
        journal.undo().expect_err("local undo fails halfway on replaced f0000");
        assert!(dst.join("f0001.txt").is_file() && dst.join("f0002.txt").is_file() && dst.join("f0003.txt").is_file());
        journal.undo().expect_err("f0000 is still not ours, so its second try is the last");
        let _ = journal.undo();
        for i in 1..4 {
            assert!(!dst.join(format!("f{i:04}.txt")).exists(), "local list::moved updated inode for f{i:04}");
        }
    }
}

#[test]
fn undo_hard_linked_moved_files_restores_both_cleanly() {
    let _reset = Reset;
    durable::test_reset();
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-hardlink");
    let src = d.dir("from");
    let dst = d.dir("to");
    std::fs::write(dst.join("before.txt"), "lead").unwrap();
    std::fs::write(dst.join("a.txt"), "shared").unwrap();
    std::fs::hard_link(dst.join("a.txt"), dst.join("b.txt")).unwrap();
    std::fs::write(dst.join("after.txt"), "tail").unwrap();
    let steps: Vec<Step> = ["before.txt", "a.txt", "b.txt", "after.txt"]
        .into_iter()
        .map(|name| {
            let p_from = src.join(name);
            let p_to = dst.join(name);
            let id = ItemIdentity::inspect(&p_to).unwrap();
            Step::Moved { from: p_from, to: p_to, before: id.clone(), after: id, rename_fat: false }
        })
        .collect();
    let mut journal = Journal::new();
    journal.push(Entry { op: "move".to_string(), steps });
    journal.undo().expect("undo of hard-linked moved files succeeds");
    for (name, body) in [("before.txt", "lead"), ("a.txt", "shared"), ("b.txt", "shared"), ("after.txt", "tail")] {
        assert!(!dst.join(name).exists(), "{name} moved back from dst");
        assert_eq!(std::fs::read_to_string(src.join(name)).unwrap(), body);
    }

    // Also exercise cross-device EXDEV on the first hard-linked sibling so its unlink shifts the sibling's ctime.
    let src2 = d.dir("from2");
    let dst2 = d.dir("to2");
    std::fs::write(dst2.join("a.txt"), "shared2").unwrap();
    std::fs::hard_link(dst2.join("a.txt"), dst2.join("b.txt")).unwrap();
    let steps2: Vec<Step> = ["a.txt", "b.txt"]
        .into_iter()
        .map(|name| {
            let p_from = src2.join(name);
            let p_to = dst2.join(name);
            let id = ItemIdentity::inspect(&p_to).unwrap();
            Step::Moved { from: p_from, to: p_to, before: id.clone(), after: id, rename_fat: false }
        })
        .collect();
    let mut j2 = Journal::new();
    j2.push(Entry { op: "move".to_string(), steps: steps2 });
    crate::backend::renamecompat::test_fail_renameat2(18);
    j2.undo().expect("cross-device EXDEV undo of hard-linked siblings succeeds");
    for name in ["a.txt", "b.txt"] {
        assert!(!dst2.join(name).exists());
        assert_eq!(std::fs::read_to_string(src2.join(name)).unwrap(), "shared2");
    }
}

#[test]
fn an_undo_batch_with_a_vanished_source_cannot_be_retried() {
    let _reset = Reset;
    let _force = ForceCopyGuard::hold();
    let d = TestDir::new("xfs-undo-gone");
    d.dir("from");
    d.dir("to");
    let source = d.file("to/file", "data");
    let target = d.join("from/file");
    let id = ItemIdentity::inspect(&source).unwrap();
    let mut batch = UndoBatch::new();
    batch.move_step(&target, &source, &id, "", &mut |_, _| {}).unwrap();
    std::fs::remove_file(source).unwrap();
    let error = batch.flush("", &mut |_, _| {}).unwrap_err();
    assert!(error.msg.ends_with("was gone before the move finished; the copy stays"));
    assert!(!batch.retry_safe);
    assert!(batch.landed.is_empty());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "data");
}
