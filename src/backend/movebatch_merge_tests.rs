// Regression and safety tests for batched cross-device merge moves.
use super::*;
use crate::backend::collide::{Ask, Question};
use crate::backend::copyfile::test_force_exdev;
use crate::backend::durable::{self, Durability};
use crate::backend::movebatch::{BOTH_KEPT, SYNCFS_MIN};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal, Step};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const EIO: i32 = 5;

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        test_force_exdev(false);
        durable::test_reset();
    }
}

fn inner_policy(src: &Path, dest: &Path, mode: &str) -> crate::backend::collide::Policy {
    let mut seen = HashMap::new();
    let dst_top = dest.join(src.file_name().unwrap());
    if let Ok(there) = ItemIdentity::inspect(&dst_top) {
        seen.insert(src.to_path_buf(), there);
    }
    let outer = Question {
        id: 11,
        dest: dest.to_path_buf(),
        seen,
        twins: Default::default(),
        menu: None,
        fat: None,
    };
    let paths = vec![src.to_string_lossy().into_owned()];
    let q = crate::backend::merge::combine(outer, crate::backend::merge::walk(&paths, dest, None));
    Ask {
        word: Some("merge".to_string()),
        id: 11,
        inner: Some(mode.to_string()),
        fat: None,
    }
    .policy(Some(q), dest)
    .inner()
}

fn run_merge_move(
    src: &Path,
    dst_top: &Path,
    dest: &Path,
    mode: &str,
) -> (Result<(), FleaError>, Vec<Step>, Counts) {
    let inner = inner_policy(src, dest, mode);
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = std::sync::atomic::AtomicU64::new(0);
    let mut ctx = Durability::begin(dest);
    let mut counts = Counts::default();
    let mut steps = Vec::new();
    let r = mergeapply::merge_folder(
        1, src, dst_top, dest, true, &inner, &mut steps, &cancel, &tx, 0, "trip", &settled,
        &mut ctx, &mut counts,
    );
    (r, steps, counts)
}

#[test]
fn merge_move_128_files_uses_two_syncfs_and_zero_file_fsyncs() {
    let _reset = Reset;
    durable::test_reset();
    test_force_exdev(true);
    let d = TestDir::new("xfs-merge-128");
    let src = d.dir("from/trip");
    let dest = d.dir("to");
    let dst = d.dir("to/trip");
    for i in 0..128 {
        d.file(&format!("from/trip/f{i:03}.txt"), &format!("body-{i}"));
    }
    let (r, steps, counts) = run_merge_move(&src, &dst, &dest, "skip");
    r.expect("128-file cross-device merge move succeeds");
    assert_eq!(counts.merged, 128);
    assert_eq!(durable::test_counts(), (0, 0), "no per-file fsync on fixed disk");
    assert_eq!(durable::test_syncfs_count(), 2, "two syncfs batches for 128 files");
    assert!(!src.exists(), "emptied source folder removed");
    assert_eq!(steps.len(), 129, "128 Moved + 1 RemovedEmptyDir");
    for i in 0..128 {
        assert_eq!(
            std::fs::read_to_string(dst.join(format!("f{i:03}.txt"))).unwrap(),
            format!("body-{i}")
        );
    }
}

#[test]
fn durable_merge_128_files_and_small_fixed_batches_avoid_syncfs() {
    let _reset = Reset;
    durable::test_reset();
    test_force_exdev(true);
    let d = TestDir::new("xfs-merge-dur-small");
    let src = d.dir("from/trip");
    let dest = d.dir("to");
    let dst = d.dir("to/trip");
    for i in 0..128 {
        d.file(&format!("from/trip/f{i:03}.txt"), "d");
    }
    durable::test_mark_durable(&dest);
    let (r, _, counts) = run_merge_move(&src, &dst, &dest, "skip");
    r.expect("durable merge succeeds");
    assert_eq!(counts.merged, 128);
    assert_eq!(durable::test_counts(), (128, 2), "128 file fsyncs + 2 batch dir fsyncs");

    // Below SYNCFS_MIN (1 and 10 files): fixed disk uses per-file confirm and zero syncfs.
    for n in [1usize, 10] {
        durable::test_reset();
        let sn = d.dir(&format!("s{n}/trip"));
        let dn = d.dir(&format!("d{n}"));
        let dtn = d.dir(&format!("d{n}/trip"));
        for i in 0..n {
            d.file(&format!("s{n}/trip/f{i}.txt"), "small");
        }
        let (rn, _, cn) = run_merge_move(&sn, &dtn, &dn, "skip");
        rn.expect("small merge succeeds");
        assert_eq!(cn.merged, n);
        assert_eq!(durable::test_counts(), (n, n), "n={n} syncs file + dir per item");
        assert_eq!(durable::test_syncfs_count(), 0, "n={n} avoids syncfs on busy disk");
    }

    // At SYNCFS_MIN (32 files): switches to one syncfs.
    durable::test_reset();
    let s32 = d.dir("s32/trip");
    let d32 = d.dir("d32");
    let dt32 = d.dir("d32/trip");
    for i in 0..SYNCFS_MIN {
        d.file(&format!("s32/trip/f{i:02}.txt"), "batch");
    }
    let (r32, _, c32) = run_merge_move(&s32, &dt32, &d32, "skip");
    r32.expect("threshold merge succeeds");
    assert_eq!(c32.merged, SYNCFS_MIN);
    assert_eq!(durable::test_counts(), (0, 0));
    assert_eq!(durable::test_syncfs_count(), 1);
}

#[test]
fn merge_failed_confirm_and_changed_source_keep_sources_whole() {
    let _reset = Reset;
    durable::test_reset();
    test_force_exdev(true);
    let d = TestDir::new("xfs-merge-safety");
    // Fail syncfs on a >= SYNCFS_MIN batch: every source stays whole.
    let src = d.dir("from/trip");
    let dest = d.dir("to");
    let dst = d.dir("to/trip");
    for i in 0..SYNCFS_MIN {
        d.file(&format!("from/trip/f{i:02}.txt"), &format!("m-{i}"));
    }
    durable::test_set_syncfs_errno(EIO);
    let (r, steps, counts) = run_merge_move(&src, &dst, &dest, "skip");
    durable::test_set_syncfs_errno(0);
    let err = r.expect_err("failed confirm must fail merge");
    assert!(err.msg.contains(DIR_UNCONFIRMED), "got: {}", err.msg);
    assert_eq!(counts.merged, 0);
    assert_eq!(steps.len(), SYNCFS_MIN);
    assert!(steps.iter().all(|s| matches!(s, Step::Copied { .. })));
    for i in 0..SYNCFS_MIN {
        assert_eq!(std::fs::read_to_string(src.join(format!("f{i:02}.txt"))).unwrap(), format!("m-{i}"));
    }

    // Fail per-file confirm on a small (< SYNCFS_MIN) batch: every source stays whole too.
    let s4 = d.dir("s4/trip");
    let d4 = d.dir("d4");
    let dt4 = d.dir("d4/trip");
    for i in 0..4 {
        d.file(&format!("s4/trip/f{i}.txt"), &format!("s-{i}"));
    }
    durable::test_set_fail_files(true);
    let (r4, steps4, counts4) = run_merge_move(&s4, &dt4, &d4, "skip");
    durable::test_set_fail_files(false);
    r4.expect_err("small batch failed confirm fails merge");
    assert_eq!((counts4.merged, steps4.len()), (0, 4));
    for i in 0..4 {
        assert_eq!(std::fs::read_to_string(s4.join(format!("f{i}.txt"))).unwrap(), format!("s-{i}"));
    }

    let cs = d.dir("cs");
    let cd = d.dir("cd");
    let f0 = d.file("cs/a.txt", "before");
    let f1 = d.file("cs/b.txt", "keep");
    let cancel = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let (mut carried, mut manifest, mut ctx) = (0u64, None, Durability::begin(&cd));
    let (mut csteps, mut ccounts, mut batch) = (Vec::new(), Counts::default(), MergeBatch::new(&cs));
    for (p, name) in [(&f0, "a.txt"), (&f1, "b.txt")] {
        let meta = p.symlink_metadata().unwrap();
        let mut land = LandCtx {
            moving: true, cancel: &cancel, sink: &mut sink, carried: &mut carried,
            manifest: &mut manifest, ctx: &mut ctx, steps: &mut csteps,
        };
        batch.land_file(p, &cd.join(name), name.to_string(), false, &meta, &mut land, &mut ccounts).unwrap();
    }
    std::fs::write(&f0, "after-edit-longer").unwrap();
    batch.close(&mut csteps, &mut ctx, &mut ccounts);
    assert_eq!(ccounts.merged, 1);
    assert_eq!(ccounts.failed.len(), 1);
    assert!(ccounts.failed[0].contains(BOTH_KEPT), "got: {:?}", ccounts.failed);
    assert_eq!(std::fs::read_to_string(&f0).unwrap(), "after-edit-longer");
    assert_eq!(std::fs::read_to_string(cd.join("a.txt")).unwrap(), "before");
    assert!(!f1.exists());
}

#[test]
fn merge_move_mixed_cancel_readonly_and_undo_redo() {
    let _reset = Reset;
    durable::test_reset();
    test_force_exdev(true);
    let d = TestDir::new("xfs-merge-mixed");
    let src = d.dir("from/trip");
    d.dir("from/trip/sub");
    let dest = d.dir("to");
    let dst = d.dir("to/trip");
    d.dir("to/trip/sub");
    d.file("from/trip/sub/a.txt", "a");
    d.file("from/trip/collide.txt", "new");
    d.file("to/trip/collide.txt", "old");
    std::os::unix::fs::symlink("/nowhere/target", src.join("sym")).unwrap();
    let raw_name = OsStr::from_bytes(b"bad-\xff-name.txt");
    std::fs::write(src.join(raw_name), "raw-bytes").unwrap();

    let (r, steps, counts) = run_merge_move(&src, &dst, &dest, "keep");
    r.expect("mixed merge move succeeds");
    assert_eq!((counts.merged, counts.kept_both), (4, 1));
    assert!(!src.exists());
    assert_eq!(std::fs::read_to_string(dst.join(raw_name)).unwrap(), "raw-bytes");
    assert_eq!(std::fs::read_link(dst.join("sym")).unwrap(), Path::new("/nowhere/target"));

    let mut journal = Journal::new();
    journal.push(Entry { op: "move".to_string(), steps });
    journal.undo().expect("undo mixed merge succeeds");
    assert_eq!(std::fs::read_to_string(src.join("sub/a.txt")).unwrap(), "a");
    assert_eq!(std::fs::read_to_string(src.join(raw_name)).unwrap(), "raw-bytes");
    assert_eq!(std::fs::read_to_string(src.join("collide.txt")).unwrap(), "new");
    assert_eq!(std::fs::read_to_string(dst.join("collide.txt")).unwrap(), "old");

    let (tx, _rx) = channel();
    let cancel = AtomicBool::new(false);
    journal.redo(2, &cancel, &tx).expect("redo mixed merge succeeds");
    assert!(!src.exists());
    assert_eq!(std::fs::read_to_string(dst.join(raw_name)).unwrap(), "raw-bytes");

    let ro_src = d.dir("ro_from/trip");
    let ro_dest = d.dir("ro_to");
    let ro_dst = d.dir("ro_to/trip");
    d.file("ro_from/trip/stay.txt", "safe");
    std::fs::set_permissions(&ro_dst, std::fs::Permissions::from_mode(0o500)).unwrap();
    let (ro_r, _, _) = run_merge_move(&ro_src, &ro_dst, &ro_dest, "skip");
    std::fs::set_permissions(&ro_dst, std::fs::Permissions::from_mode(0o700)).unwrap();
    ro_r.expect_err("read-only target fails");
    assert_eq!(std::fs::read_to_string(ro_src.join("stay.txt")).unwrap(), "safe");

    let c_src = d.dir("c_from/trip");
    let c_dest = d.dir("c_to");
    let c_dst = d.dir("c_to/trip");
    for i in 0..8 {
        d.file(&format!("c_from/trip/f{i:02}.txt"), "payload");
    }
    let cflag = AtomicBool::new(false);
    let (mut carried, mut manifest, mut ctx) = (0u64, None, Durability::begin(&c_dest));
    let (mut csteps, mut ccounts, mut batch) = (Vec::new(), Counts::default(), MergeBatch::new(&c_src));
    let mut cancelled = false;
    for i in 0..8 {
        if i == 4 { cflag.store(true, Ordering::Relaxed); }
        let s = c_src.join(format!("f{i:02}.txt"));
        let t = c_dst.join(format!("f{i:02}.txt"));
        let meta = s.symlink_metadata().unwrap();
        let mut sink = |_: u64, _: u64| {};
        let mut land = LandCtx {
            moving: true, cancel: &cflag, sink: &mut sink, carried: &mut carried,
            manifest: &mut manifest, ctx: &mut ctx, steps: &mut csteps,
        };
        if batch.land_file(&s, &t, format!("f{i:02}.txt"), false, &meta, &mut land, &mut ccounts).is_err() {
            cancelled = true;
            break;
        }
    }
    batch.close(&mut csteps, &mut ctx, &mut ccounts);
    assert!(cancelled && ccounts.merged == 4 && csteps.len() == 4);
    for i in 0..4 {
        assert!(!c_src.join(format!("f{i:02}.txt")).exists() && c_dst.join(format!("f{i:02}.txt")).is_file());
    }
    for i in 4..8 {
        assert!(c_src.join(format!("f{i:02}.txt")).is_file() && !c_dst.join(format!("f{i:02}.txt")).exists());
    }
}

#[test]
fn remote_source_merge_skips_batch_confirm() {
    let _reset = Reset;
    let d = TestDir::new("xfs-merge-remote-src");
    let remote = d.dir("remote/trip");
    let dest = d.dir("local");
    let dst = d.dir("local/trip");
    for i in 0..40 {
        d.file(&format!("remote/trip/f{i:03}.txt"), &format!("payload-{i}"));
    }
    let body = format!("21 1 8:1 / {} rw - fuse.sshfs remote: rw\n", remote.display());
    let _guard = crate::backend::iomount::test_hold_body(body);
    assert!(!MergeBatch::new(&remote).enabled());
    test_force_exdev(true);
    durable::test_reset();
    let (r, _, counts) = run_merge_move(&remote, &dst, &dest, "skip");
    r.expect("remote-source merge succeeds via move_any");
    assert_eq!(counts.merged, 40);
    assert_eq!(durable::test_syncfs_count(), 0);
    assert_eq!(durable::test_counts(), (40, 40));
}

#[test]
fn merge_move_with_hard_linked_files_moves_both_cleanly() {
    let _reset = Reset;
    durable::test_reset();
    test_force_exdev(true);
    let d = TestDir::new("xfs-merge-hardlink");
    let src = d.dir("from/trip");
    let dest = d.dir("to");
    let dst = d.dir("to/trip");
    d.file("from/trip/before.txt", "lead");
    d.file("from/trip/a.txt", "shared");
    std::fs::hard_link(src.join("a.txt"), src.join("b.txt")).unwrap();
    d.file("from/trip/after.txt", "tail");

    let (r, _, counts) = run_merge_move(&src, &dst, &dest, "skip");
    r.expect("cross-drive merge of hard-linked files succeeds");
    assert_eq!(counts.merged, 4);
    assert!(counts.failed.is_empty(), "unexpected failures: {:?}", counts.failed);
    assert!(!src.exists(), "emptied source folder removed");
    for (name, body) in [("before.txt", "lead"), ("a.txt", "shared"), ("b.txt", "shared"), ("after.txt", "tail")] {
        assert_eq!(std::fs::read_to_string(dst.join(name)).unwrap(), body);
    }

    // Keep Both collision path (Place::Land with !replace) also flushes hard-linked siblings cleanly.
    let k_src = d.dir("k_from/trip");
    let k_dest = d.dir("k_to");
    let k_dst = d.dir("k_to/trip");
    d.file("k_from/trip/a.txt", "new-shared");
    std::fs::hard_link(k_src.join("a.txt"), k_src.join("b.txt")).unwrap();
    d.file("k_to/trip/a.txt", "old-a");
    d.file("k_to/trip/b.txt", "old-b");
    let (kr, _, kcounts) = run_merge_move(&k_src, &k_dst, &k_dest, "keep");
    kr.expect("keep-both merge of hard-linked files succeeds");
    assert_eq!((kcounts.merged, kcounts.kept_both), (2, 2));
    assert!(kcounts.failed.is_empty(), "unexpected keep-both failures: {:?}", kcounts.failed);
    assert!(!k_src.exists(), "keep-both source folder removed");
}
