// Paired Round 7 regression tests: last-child cancellation preserving earlier sibling failures
// (collision and no-collision arms) and sub-quadratic PinnedDirs::reserve_slot descendant checks.
use super::super::DestDir;
use super::{merge_policy_full, Guard, ModeGuard};
use crate::backend::copyfile::test_cancel_after_write;
use crate::backend::durable::{self, Durability};
use crate::backend::hometrash::set_test_trash_root;
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::Step;
use flea::bytename::ExactText as _;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;

struct R7Guard;
impl Drop for R7Guard {
    fn drop(&mut self) {
        test_cancel_after_write(false);
    }
}

fn observed_pair(dir: &std::path::Path) -> (String, String) {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2, "expected exactly 2 children: {names:?}");
    let second = names.pop().unwrap();
    let first = names.pop().unwrap();
    (first, second)
}

// Paired R7-1A (collision arm): when the first child in read_dir order fails (0000 source,
// absent dest) and the second triggers mid-stream cancel on an existing target with completed
// put-back, MergeDone must keep cancelled=true AND failed=1 naming the first child, with retry
// for that top and the restored child out of Trash; without a prior failure failed stays 0.
#[test]
fn r7_cancel_last_child_after_earlier_sibling_failure_collision() {
    let (_g, _r7) = (Guard, R7Guard);
    let d = TestDir::new("r7-cancel-after-sibling-fail-collision");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash.clone()));
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let dst_locked = d.dir("dest/trip/locked");
    let src_top = d.dir("src/trip");
    let src_locked = d.dir("src/trip/locked");
    d.file("src/trip/locked/a.txt", "payload-for-a");
    d.file("src/trip/locked/b.txt", "payload-for-b");
    let (first_name, second_name) = observed_pair(&src_locked);

    let first_src = src_locked.join(&first_name);
    let second_dst = dst_locked.join(&second_name);
    std::fs::write(&second_dst, "original target bytes").unwrap();
    std::fs::set_permissions(&first_src, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore_first = ModeGuard(first_src.clone());
    assert!(std::fs::File::open(&first_src).is_err(), "unprivileged owner cannot open 0000 file");

    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    test_cancel_after_write(true);

    run_transfer_checked(111, false, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks);
    test_cancel_after_write(false);

    let msgs: Vec<OpMsg> = rx.iter().collect();
    let item_errs: Vec<String> = msgs
        .iter()
        .filter_map(|m| match m {
            OpMsg::Item { ok: false, err, .. } => Some(err.clone()),
            _ => None,
        })
        .collect();
    let done = msgs
        .iter()
        .find_map(|m| match m {
            OpMsg::MergeDone { ok, failed, skipped, cancelled, entry, retry, .. } => {
                Some((*ok, *failed, *skipped, *cancelled, entry, retry))
            }
            _ => None,
        })
        .expect("MergeDone emitted");
    assert!(done.3, "cancelled must stay true when second child cancelled: {done:?}");
    assert_eq!(done.1, 1, "earlier sibling failure must NOT be hidden by last-child cancel: {done:?}");
    assert_eq!(done.5.len(), 1, "failed top must be queued for retry: {done:?}");
    assert_eq!(done.5[0].0, src_top, "retry must name failed top folder");
    assert!(
        item_errs.iter().any(|e| e.contains(&first_name) && e.contains("permission denied")),
        "item error must name first child and cause ({first_name}): {item_errs:?}"
    );
    assert!(
        !done.4.steps.iter().any(|s| matches!(s, Step::Trashed(_))),
        "restored second child must not remain in Trash journal: {:?}",
        done.4.steps
    );
    assert_eq!(std::fs::read_to_string(&second_dst).unwrap(), "original target bytes");
    assert_eq!(std::fs::read_dir(home_trash.join("files")).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(home_trash.join("info")).unwrap().count(), 0);

    // Control without prior failure: single colliding child cancelled keeps failed=0, empty retry.
    let dest_ok = d.dir("dest_ctrl").canonicalize().unwrap();
    let trip_ok = d.dir("dest_ctrl/trip").canonicalize().unwrap();
    d.dir("dest_ctrl/trip/locked");
    d.file("dest_ctrl/trip/locked/only.txt", "keep me");
    let src_ctrl = d.dir("src_ctrl/trip");
    d.dir("src_ctrl/trip/locked");
    d.file("src_ctrl/trip/locked/only.txt", "new payload");
    let policy_ctrl = merge_policy_full(&src_ctrl, &dest_ok, &trip_ok, "replace");
    let meta_ctrl = dest_ok.metadata().unwrap();
    let sel_ctrl = Selected::opened(&dest_ok.exact_text(), (meta_ctrl.dev(), meta_ctrl.ino()));
    let checks_ctrl = TransferChecks { selection: None, destination: Some(sel_ctrl), collision: policy_ctrl };
    let (tx_c, rx_c) = channel();
    test_cancel_after_write(true);
    run_transfer_checked(112, false, vec![src_ctrl.exact_text().into_owned()], dest_ok.clone(), Arc::new(AtomicBool::new(false)), tx_c, checks_ctrl);
    test_cancel_after_write(false);
    let ctrl = rx_c
        .iter()
        .find_map(|m| match m {
            OpMsg::MergeDone { failed, cancelled, retry, .. } => Some((failed, cancelled, retry)),
            _ => None,
        })
        .expect("control MergeDone emitted");
    assert!(ctrl.1 && ctrl.0 == 0 && ctrl.2.is_empty(), "isolated cancel keeps failed=0 and empty retry: {ctrl:?}");
}

// Paired R7-1B (no-collision arm): same two children under trip/locked, first 0000 and absent
// target, second with absent target cancelling during copy; earlier failure and retry survive.
#[test]
fn r7_cancel_last_child_after_earlier_sibling_failure_no_collision() {
    let (_g, _r7) = (Guard, R7Guard);
    let d = TestDir::new("r7-cancel-after-sibling-fail-nocoll");
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let dst_locked = d.dir("dest/trip/locked");
    let src_top = d.dir("src/trip");
    let src_locked = d.dir("src/trip/locked");
    d.file("src/trip/locked/a.txt", "payload-for-a");
    d.file("src/trip/locked/b.txt", "payload-for-b");
    let (first_name, second_name) = observed_pair(&src_locked);

    let first_src = src_locked.join(&first_name);
    std::fs::set_permissions(&first_src, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore_first = ModeGuard(first_src.clone());
    assert!(std::fs::File::open(&first_src).is_err(), "unprivileged owner cannot open 0000 file");

    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    test_cancel_after_write(true);

    run_transfer_checked(113, false, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks);
    test_cancel_after_write(false);

    let msgs: Vec<OpMsg> = rx.iter().collect();
    let item_errs: Vec<String> = msgs
        .iter()
        .filter_map(|m| match m {
            OpMsg::Item { ok: false, err, .. } => Some(err.clone()),
            _ => None,
        })
        .collect();
    let done = msgs
        .iter()
        .find_map(|m| match m {
            OpMsg::MergeDone { ok, failed, skipped, cancelled, retry, .. } => {
                Some((*ok, *failed, *skipped, *cancelled, retry))
            }
            _ => None,
        })
        .expect("MergeDone emitted");
    assert!(done.3, "no-collision arm: cancelled must stay true: {done:?}");
    assert_eq!(done.1, 1, "no-collision arm: earlier sibling failure must survive: {done:?}");
    assert_eq!(done.4.len(), 1, "no-collision arm: failed top must queue retry: {done:?}");
    assert_eq!(done.4[0].0, src_top);
    assert!(
        item_errs.iter().any(|e| e.contains(&first_name) && e.contains("permission denied")),
        "no-collision arm: item error must name first child ({first_name}): {item_errs:?}"
    );
    assert!(!dst_locked.join(&second_name).exists(), "cancelled new child partial removed");

    // Control without prior failure: single absent-target child cancelled keeps failed=0, empty retry.
    let dest_ok = d.dir("dest_ctrl").canonicalize().unwrap();
    let trip_ok = d.dir("dest_ctrl/trip").canonicalize().unwrap();
    d.dir("dest_ctrl/trip/locked");
    let src_ctrl = d.dir("src_ctrl/trip");
    d.dir("src_ctrl/trip/locked");
    d.file("src_ctrl/trip/locked/only.txt", "new payload");
    let policy_ctrl = merge_policy_full(&src_ctrl, &dest_ok, &trip_ok, "replace");
    let meta_ctrl = dest_ok.metadata().unwrap();
    let sel_ctrl = Selected::opened(&dest_ok.exact_text(), (meta_ctrl.dev(), meta_ctrl.ino()));
    let checks_ctrl = TransferChecks { selection: None, destination: Some(sel_ctrl), collision: policy_ctrl };
    let (tx_c, rx_c) = channel();
    test_cancel_after_write(true);
    run_transfer_checked(114, false, vec![src_ctrl.exact_text().into_owned()], dest_ok.clone(), Arc::new(AtomicBool::new(false)), tx_c, checks_ctrl);
    test_cancel_after_write(false);
    let ctrl = rx_c
        .iter()
        .find_map(|m| match m {
            OpMsg::MergeDone { failed, cancelled, retry, .. } => Some((failed, cancelled, retry)),
            _ => None,
        })
        .expect("control MergeDone emitted");
    assert!(ctrl.1 && ctrl.0 == 0 && ctrl.2.is_empty(), "isolated no-collision cancel keeps failed=0 and empty retry: {ctrl:?}");
}

// Paired R7-2: doubling the count of independent deep chains (32 vs 64 chains of depth 70)
// with ordered live-directory touches must scale sub-quadratically (O(chains * log D), ratio < 2.6x)
// rather than ~4x quadratic scanning of deferred and touched collections, and preserve exact
// component-prefix matching on sibling names (a, a/b, a-2, a0, a_) and normalized paths.
#[test]
fn r7_pinned_dirs_reserve_slot_scales_sub_quadratically_across_deep_chains() {
    let (_g, _r7) = (Guard, R7Guard);
    let d = TestDir::new("r7-reserve-slot-scaling");
    let dest = d.dir("dest").canonicalize().unwrap();
    const CHAINS: usize = 64;
    const DEPTH: usize = 70;
    let mut chains: Vec<Vec<(PathBuf, PathBuf)>> = Vec::with_capacity(CHAINS);
    for c in 0..CHAINS {
        let mut real = dest.join(format!("c{c:02}"));
        let mut rel = PathBuf::from(format!("c{c:02}"));
        std::fs::create_dir(&real).unwrap();
        let mut levels = Vec::with_capacity(DEPTH);
        for lv in 1..=DEPTH {
            let seg = format!("d{lv:02}");
            real = real.join(&seg);
            rel = rel.join(&seg);
            std::fs::create_dir(&real).unwrap();
            levels.push((real.clone(), rel.clone()));
        }
        chains.push(levels);
    }

    durable::test_mark_durable(&dest);
    let held = DestDir::recorded(&dest).unwrap();

    let run_deferred = |count: usize| -> usize {
        durable::test_reset_path_comparisons();
        let mut ctx = Durability::begin(held.at());
        for chain in &chains[..count] {
            for (real, rel) in chain {
                ctx.touch_pinned_path(real, &held.at().join(rel));
            }
        }
        let cmp = durable::test_take_path_comparisons();
        ctx.flush_dirs().expect("all deep chain dirs confirm cleanly");
        cmp
    };

    let c32 = run_deferred(32);
    let c64 = run_deferred(64);
    assert!(c32 > 0 && c64 > 0, "comparison counter must record reserve_slot work: c32={c32}, c64={c64}");
    assert!(
        c64 * 10 < c32 * 26,
        "reserve_slot deferred scan must scale sub-quadratically (< 2.6x when doubling 32->64 chains): c32={c32}, c64={c64}"
    );
    assert!(
        c64 < 120_000,
        "reserve_slot deferred comparisons at 64x70 must stay well below quadratic 774,144: c64={c64}"
    );

    // Also gate ordinary `touched` scaling across 32 vs 64 branches with 6 ordinary touches per branch.
    let run_touched = |count: usize| -> usize {
        durable::test_reset_path_comparisons();
        let mut ctx = Durability::begin(&dest);
        for chain in &chains[..count] {
            for (real, _) in &chain[..6] {
                ctx.touch(real);
            }
            for (real, _) in &chain[6..70] {
                ctx.touch_pinned_path(real, real);
            }
        }
        let cmp = durable::test_take_path_comparisons();
        ctx.flush_dirs().expect("touched + pinned chains confirm cleanly");
        cmp
    };
    let t32 = run_touched(32);
    let t64 = run_touched(64);
    assert!(t32 > 0 && t64 > 0, "touched comparison counter active: t32={t32}, t64={t64}");
    assert!(
        t64 * 10 < t32 * 26,
        "reserve_slot touched scan must scale sub-quadratically (< 2.6x when doubling 32->64): t32={t32}, t64={t64}"
    );

    // Verify component-boundary precision on sibling names (a, a/b, a-2, a0, a_) and normalized lookups.
    let dest2 = d.dir("dest_sib").canonicalize().unwrap();
    let dir_a = d.dir("dest_sib/a");
    let dir_ab = d.dir("dest_sib/a/b");
    let sibs = [d.dir("dest_sib/a-2"), d.dir("dest_sib/a0"), d.dir("dest_sib/a_")];
    let fillers: Vec<PathBuf> = (0..64).map(|i| d.dir(&format!("dest_sib/f{i:02}"))).collect();
    durable::test_mark_durable(&dest2);
    let mut ctx_sib = Durability::begin(&dest2);
    for s in &sibs {
        ctx_sib.touch(s);
    }
    ctx_sib.touch_pinned_path(&dir_a, &dir_a);
    for f in &fillers[..63] {
        ctx_sib.touch_pinned_path(f, f);
    }
    durable::test_reset_counts();
    ctx_sib.touch_pinned_path(&fillers[63], &fillers[63]);
    assert_eq!(
        durable::test_counts().1,
        64,
        "sibling touches a-2/a0/a_ must NOT demote `a` on spill (all 64 victims sync immediately)"
    );
    ctx_sib.flush_dirs().expect("flush siblings");

    // When `a/b` is in `touched`, `a` (even named with trailing slash or `/./`) MUST demote on spill.
    let mut ctx_desc = Durability::begin(&dest2);
    ctx_desc.touch(&dir_ab);
    ctx_desc.touch_pinned_path(&dir_a, &dest2.join("./a/"));
    for f in &fillers[..63] {
        ctx_desc.touch_pinned_path(f, f);
    }
    durable::test_reset_counts();
    ctx_desc.touch_pinned_path(&fillers[63], &fillers[63]);
    assert_eq!(
        durable::test_counts().1,
        63,
        "descendant `a/b` must demote `./a/` on spill while syncing the 63 unrelated fillers"
    );
    ctx_desc.flush_dirs().expect("flush descendant and demoted parent");
    assert_eq!(durable::test_counts().1, 66, "f63, a/b, and demoted a all confirm at finish");
}
