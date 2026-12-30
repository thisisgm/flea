// Paired Round 6 regression tests: Deferred put-back peak dir fds, deep staged Move a1..a65
// without premature reopen, mid-stream last-Copy-child cancel, and closes_failed preserving
// the first distinguishable deferred confirmation error.
use super::super::DestDir;
use super::{merge_policy_full, Guard, ModeGuard};
use crate::backend::collide::{cancelled, cancelled_without_failed_restore, STILL_IN_TRASH};
use crate::backend::copyfile::{
    copy_any, landed, move_cross_device_checked, test_cancel_after_write, test_force_exdev,
    Progress,
};
use crate::backend::durable::{self, Durability, DIR_UNCONFIRMED, EIO};
use crate::backend::hometrash::set_test_trash_root;
use crate::backend::menu_actions::Selected;
use crate::backend::mergeapply::{replacing_deferred, Deferred};
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::Step;
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;

struct R6Guard;
impl Drop for R6Guard {
    fn drop(&mut self) {
        test_cancel_after_write(false);
        landed::test_fail_closes(None);
    }
}

// Paired R6-1: 61 sibling replacements + item 62 `p/a/x` whose landing renames now-empty `p/a`
// to `p/saved` and fails without adding steps must drain outer pins before put-back restore so
// peak destination dir fds stay <= 64 and any prior flush error is preserved through settle.
#[test]
fn r6_deferred_put_back_after_61_replacements_peak_fds_at_most_64() {
    let (_g, _r6) = (Guard, R6Guard);
    let d = TestDir::new("r6-deferred-putback-peak-64");
    set_test_trash_root(Some(d.dir("home-trash")));
    let dest = d.dir("dest");
    for i in 0..61 {
        d.dir(&format!("dest/s{i:02}"));
        d.file(&format!("dest/s{i:02}/item.txt"), "old");
    }
    let pa = d.dir("dest/p/a");
    let psaved = dest.join("p/saved");
    d.file("dest/p/a/x.txt", "original x");

    let held = DestDir::recorded(&dest).unwrap();
    let baseline = durable::test_open_under(&dest);
    durable::test_track_peak_under(Some(dest.clone()));
    let (mut deferred, mut steps, cancel) = (Deferred::begin(), Vec::new(), AtomicBool::new(false));
    for i in 0..61 {
        let item = held.at().join(format!("s{i:02}/item.txt"));
        let real = dest.join(format!("s{i:02}/item.txt"));
        replacing_deferred(&item, &mut steps, &mut deferred, &cancel, |_| {
            std::fs::write(&real, "new").unwrap();
            Ok(())
        })
        .expect("sibling replace succeeds");
    }
    let err = replacing_deferred(&held.at().join("p/a/x.txt"), &mut steps, &mut deferred, &cancel, |_| {
        std::fs::rename(&pa, &psaved).unwrap();
        Err(FleaError { where_: "transfer".into(), path: "p/a/x.txt".into(), msg: "simulated land failure".into() })
    })
    .expect_err("item 62 land failed");
    assert_eq!(err.msg, "simulated land failure");
    assert_eq!(std::fs::read_to_string(dest.join("p/a/x.txt")).unwrap(), "original x");
    assert!(psaved.is_dir(), "renamed sibling folder stays intact");
    assert_eq!(steps.len(), 61, "completed put-back truncates item 62 step");
    deferred.settle(&mut steps).expect("clean settle succeeds");
    let peak = durable::test_take_peak_open().saturating_sub(baseline);
    assert!(peak <= 64, "Deferred put-back peak open dir fds exceeded 64: {peak}");
    assert_eq!(durable::test_open_under(&dest), baseline);

    // Repeat with sibling 0 at mode 0300 (O_PATH -> EBADF on drain) to prove the flush error
    // recorded when draining before put-back is preserved through final settle.
    let dest2 = d.dir("dest2");
    let locked0 = d.dir("dest2/s00");
    let _restore_locked0 = ModeGuard(locked0.clone());
    d.file("dest2/s00/item.txt", "old0");
    for i in 1..61 {
        d.dir(&format!("dest2/s{i:02}"));
        d.file(&format!("dest2/s{i:02}/item.txt"), "old");
    }
    let pa2 = d.dir("dest2/p/a");
    let psaved2 = dest2.join("p/saved");
    d.file("dest2/p/a/x.txt", "original x2");
    std::fs::set_permissions(&locked0, std::fs::Permissions::from_mode(0o300)).unwrap();

    let held2 = DestDir::recorded(&dest2).unwrap();
    let baseline2 = durable::test_open_under(&dest2);
    durable::test_track_peak_under(Some(dest2.clone()));
    let (mut deferred2, mut steps2) = (Deferred::begin(), Vec::new());
    for i in 0..61 {
        let item = held2.at().join(format!("s{i:02}/item.txt"));
        let real = dest2.join(format!("s{i:02}/item.txt"));
        replacing_deferred(&item, &mut steps2, &mut deferred2, &cancel, |_| {
            std::fs::write(&real, "new").unwrap();
            Ok(())
        })
        .expect("sibling replace succeeds");
    }
    let _ = replacing_deferred(&held2.at().join("p/a/x.txt"), &mut steps2, &mut deferred2, &cancel, |_| {
        std::fs::rename(&pa2, &psaved2).unwrap();
        Err(FleaError { where_: "transfer".into(), path: "p/a/x.txt".into(), msg: "simulated land failure 2".into() })
    })
    .expect_err("item 62 land failed");
    assert_eq!(std::fs::read_to_string(dest2.join("p/a/x.txt")).unwrap(), "original x2");
    let settle_err = deferred2
        .settle(&mut steps2)
        .expect_err("first flush error from 0300 sibling must survive drain before put-back");
    assert_eq!(settle_err.raw_os_error(), Some(9), "expected EBADF from 0300 pin: {settle_err:?}");
    let peak2 = durable::test_take_peak_open().saturating_sub(baseline2);
    assert!(peak2 <= 64, "Deferred put-back with 0300 flush error peak exceeded 64: {peak2}");
    assert_eq!(durable::test_open_under(&dest2), baseline2);
}

// Paired R6-2: deep staged Move (a1..a65) demoting a1 into `deferred` must not reopen unpublished
// `T/a1` by final name when touching staged `T` before publication, while preserving deepest-first
// confirmation after publication and keeping post-publication spill ordering intact.
#[test]
fn r6_deep_staged_move_a1_through_a65_succeeds_without_reopen_fault() {
    let (_g, _r6) = (Guard, R6Guard);
    let d = TestDir::new("r6-deep-staged-move-a65");
    let dest = d.dir("dest").canonicalize().unwrap();
    let stage_t = d.dir("dest/.stage_T");
    let (mut stage_dirs, mut rel_chain) = (Vec::with_capacity(65), Vec::with_capacity(65));
    let (mut cur_stage, mut cur_rel) = (stage_t.clone(), PathBuf::from("T"));
    for i in 1..=65 {
        let name = format!("a{i:02}");
        cur_stage = cur_stage.join(&name);
        cur_rel = cur_rel.join(&name);
        std::fs::create_dir(&cur_stage).unwrap();
        stage_dirs.push(cur_stage.clone());
        rel_chain.push(cur_rel.clone());
    }

    durable::test_mark_durable(&dest);
    let held = DestDir::recorded(&dest).unwrap();
    let mut ctx = Durability::begin(held.at());
    let fds: Vec<std::fs::File> = stage_dirs.iter().map(|p| std::fs::File::open(p).unwrap()).collect();
    let stage_t_fd = std::fs::File::open(&stage_t).unwrap();

    // Descent: each file pins a1..a65 under logical names T/a1..T/a1/.../a65 while T is unpublished.
    for i in 0..65 {
        ctx.touch_pinned_file(&fds[i], &held.at().join(&rel_chain[i]));
    }
    // Ascent: leaving a65..a2 hits existing/deferred pins; leaving a1 touches unpublished staged T.
    for i in (1..65).rev() {
        ctx.touch_pinned_file(&fds[i], &held.at().join(&rel_chain[i]));
        ctx.touch_pinned_file(&fds[i - 1], &held.at().join(&rel_chain[i - 1]));
    }
    ctx.touch_pinned_file(&fds[0], &held.at().join(&rel_chain[0]));
    ctx.touch_pinned_file(&stage_t_fd, &held.at().join("T"));

    // Publish T, then confirm Move via flush_dirs_for_many; must succeed with no injected fault.
    std::fs::rename(&stage_t, dest.join("T")).unwrap();
    ctx.touch_pinned_file(&stage_t_fd, &held.at().join("T"));
    durable::test_reset_counts();
    ctx.flush_dirs_for_many(&[held.at().join("T")])
        .expect("deep staged a1..a65 Move confirmation must succeed after publication");
    assert_eq!(durable::test_counts().1, 2, "deferred T/a01 and pinned T must both sync after publication");

    // Post-publication spill-order check: when T is live and T/a01 is deferred, spilling 64
    // unrelated siblings must NOT sync T before deferred T/a01.
    let mut ctx2 = Durability::begin(held.at());
    for i in 0..65 {
        ctx2.touch_pinned_file(&fds[i], &held.at().join(&rel_chain[i]));
    }
    ctx2.touch_pinned_file(&stage_t_fd, &held.at().join("T"));
    durable::test_reset_counts();
    for i in 0..64 {
        let u = d.dir(&format!("dest/u{i:02}"));
        let fu = std::fs::File::open(&u).unwrap();
        ctx2.touch_pinned_file(&fu, &held.at().join(format!("u{i:02}")));
    }
    assert_eq!(durable::test_counts().1, 63, "spill must sync only the 63 unrelated siblings and demote T");
    ctx2.flush_dirs().expect("final flush confirms deferred T/a01, T, and u63");
    assert_eq!(durable::test_counts().1, 66, "u63, deferred T/a01, and deferred T all flush at finish");

    // End-to-end forced-EXDEV staged Move of a real 65-deep tree with a file at every level.
    let dest3 = d.dir("dest3").canonicalize().unwrap();
    let src_t = d.dir("src_deep/T");
    let mut cur_src = src_t.clone();
    for i in 1..=65 {
        cur_src = cur_src.join(format!("a{i:02}"));
        std::fs::create_dir(&cur_src).unwrap();
        std::fs::write(cur_src.join("00_file.txt"), format!("level-{i}")).unwrap();
    }
    durable::test_mark_durable(&dest3);
    test_force_exdev(true);
    let held3 = DestDir::recorded(&dest3).unwrap();
    let mut ctx3 = Durability::begin(held3.at());
    let cancel = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = Progress {
        cancel: &cancel, on_bytes: &mut sink, tree: None, partial: None,
        manifest: None, durability: Some(&mut ctx3), for_move: true, copied_entries: 0,
    };
    move_cross_device_checked(&src_t, &held3.at().join("T"), &mut p)
        .unwrap_or_else(|e| panic!("65-deep staged Move failed: {}", e.error.msg));
    ctx3.flush_dirs().expect("final flush of 65-deep Move succeeds");
    assert!(!src_t.exists(), "source tree removed after clean 65-deep staged Move");
    let mut check = dest3.join("T");
    for i in 1..=65 {
        check = check.join(format!("a{i:02}"));
    }
    assert_eq!(std::fs::read_to_string(check.join("00_file.txt")).unwrap(), "level-65");
}

// Paired R6-3: cancellation during streaming of the last (single) Copy child under a 0300 parent
// must propagate cancellation before path prefixing, emitting cancelled=true, failed=0, empty
// retry, intact restored file, truncated journal, and visible confirmation error.
#[test]
fn r6_cancel_mid_stream_last_copy_child_emits_cancelled_no_retry() {
    let (_g, _r6) = (Guard, R6Guard);
    let d = TestDir::new("r6-cancel-midstream-last-child");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash.clone()));
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let locked = d.dir("dest/trip/locked");
    let _restore_locked = ModeGuard(locked.clone());
    let dst_file = d.file("dest/trip/locked/a.txt", "original bytes");
    let src_top = d.dir("src/trip");
    d.dir("src/trip/locked");
    d.file("src/trip/locked/a.txt", "replacement payload bytes");

    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o300)).unwrap();
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    test_cancel_after_write(true);

    run_transfer_checked(105, false, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks);
    test_cancel_after_write(false);

    let done = rx
        .iter()
        .find_map(|msg| match msg {
            OpMsg::MergeDone { ok, failed, skipped, cancelled: was_cancelled, entry, retry, durable, note, merged, .. } => {
                Some((ok, failed, skipped, was_cancelled, entry, retry, durable, note, merged))
            }
            _ => None,
        })
        .expect("MergeDone emitted");
    assert!(done.3, "mid-stream cancel of last Copy child must emit cancelled=true: {done:?}");
    assert_eq!(done.1, 0, "mid-stream cancel must not count as failed: {done:?}");
    assert!(done.5.is_empty(), "mid-stream cancel must not queue retry: {done:?}");
    assert_eq!(done.8, 0, "cancelled child must not count as merged: {done:?}");
    assert!(!done.6, "0300 confirmation error must keep durable=false: {done:?}");
    assert!(
        done.7.contains(DIR_UNCONFIRMED) && done.7.contains("the operation could not finish"),
        "visible confirmation error must surface: {done:?}"
    );
    assert!(
        !done.4.steps.iter().any(|s| matches!(s, Step::Trashed(_))),
        "completed put-back must truncate Step::Trashed from journal: {:?}",
        done.4.steps
    );
    assert_eq!(std::fs::read_to_string(&dst_file).unwrap(), "original bytes", "put-back must restore original file");
    assert_eq!(std::fs::read_dir(home_trash.join("files")).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(home_trash.join("info")).unwrap().count(), 0);

    // Genuine failed put-back on cancel (carrying STILL_IN_TRASH) remains classified as a failure.
    let failed_putback = format!("cancelled{STILL_IN_TRASH} (disk error)");
    assert!(cancelled(&failed_putback));
    assert!(!cancelled_without_failed_restore(&failed_putback));
}

// Paired R6-4: failed held-file close in `durable::finish` must retain an earlier deferred
// confirmation error alongside FILE_UNCONFIRMED, and distinguishable causes must prove the
// first recorded error survives without being overwritten by a second cause.
#[test]
fn r6_failed_close_preserves_deferred_error_and_first_distinct_cause() {
    let (_g, _r6) = (Guard, R6Guard);
    let d = TestDir::new("r6-failed-close-deferred-err");
    let src = d.file("a.txt", "body");
    let out = d.dir("out");
    durable::test_mark_durable(&out);
    let mut durability = Durability::begin(&out);
    durability.batch_syncfs = true;
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = Progress {
        cancel: &flag, on_bytes: &mut sink, tree: None, partial: None,
        manifest: None, durability: Some(&mut durability), for_move: false, copied_entries: 0,
    };
    copy_any(&src, &out.join("a.txt"), &mut p).expect("copy lands and is held");
    drop(p);
    assert_eq!(durability.held_len(), 1);
    landed::test_fail_closes(Some(EIO));
    durability.flush_dirs().expect("syncfs confirms batch and starts failing close wave");
    landed::test_fail_closes(None);
    durability.note_deferred_sync_error(&io::Error::other("distinct marker"));
    durability.note_deferred_sync_error(&io::Error::other("second distinct cause"));
    let (tx, _rx) = channel();
    let done = durable::finish(77, &tx, &mut durability, &out, 1);
    assert!(!done.ok, "failed close + deferred error must keep ok=false");
    assert!(done.note.contains(landed::FILE_UNCONFIRMED), "FILE_UNCONFIRMED must survive: {}", done.note);
    assert!(
        done.note.contains(DIR_UNCONFIRMED) && done.note.contains("distinct marker"),
        "deferred confirmation error marker must survive alongside FILE_UNCONFIRMED: {}",
        done.note
    );
    assert!(!done.note.contains("second distinct cause"), "first deferred error must win: {}", done.note);

    // Two distinguishable OS error kinds also prove the first cause wins.
    let mut durability2 = Durability::begin(&out);
    durability2.note_deferred_sync_error(&io::Error::from(io::ErrorKind::PermissionDenied));
    durability2.note_deferred_sync_error(&io::Error::from_raw_os_error(EIO));
    let done2 = durable::finish(78, &tx, &mut durability2, &out, 1);
    assert!(!done2.ok);
    assert_eq!(
        done2.note,
        format!("{DIR_UNCONFIRMED}: permission denied"),
        "first distinguishable OS cause must win: {}",
        done2.note
    );
}
