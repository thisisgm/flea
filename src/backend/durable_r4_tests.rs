// Candidate Round 4 seam tests: mixed-fs FAT merge source survival, mid-open peak fd cap, and O(N) touch retirement.
use crate::backend::collide::{Ask, Question};
use crate::backend::copyfile::test_force_exdev;
use crate::backend::durable::{
    self, test_set_fail_syncfs_dev, test_set_fake_dev_prefixes, test_take_peak_open,
    test_track_peak_under, Durability, DIR_UNCONFIRMED, EIO,
};
use crate::backend::homerestore::{restore_from_home, SyncBatch};
use crate::backend::hometrash::{rename_to_home, set_test_trash_root};
use crate::backend::mergeapply::{self, Counts};
use crate::backend::opsreq::destdir::DestDir;
use crate::backend::testdir::TestDir;
use crate::backend::undo::ItemIdentity;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        set_test_trash_root(None);
        test_force_exdev(false);
        durable::test_reset();
    }
}

fn merge_policy(src_top: &Path, held_dest: &Path, real_top: &Path) -> crate::backend::collide::Policy {
    let mut seen = HashMap::new();
    seen.insert(src_top.to_path_buf(), ItemIdentity::inspect(real_top).unwrap());
    let outer = Question { id: 51, dest: held_dest.to_path_buf(), seen, twins: Default::default(), menu: None, fat: None };
    let paths = vec![src_top.to_string_lossy().into_owned()];
    let q = crate::backend::merge::combine(outer, crate::backend::merge::walk(&paths, held_dest, None));
    Ask { word: Some("merge".into()), id: 51, inner: Some("replace".into()), fat: None }
        .policy(Some(q), held_dest)
        .inner()
}

// Mixed-fs held FAT merge: two small files landing under trip (simulated dev A) and trip/sub (simulated dev B)
// in BOTH orders, injecting syncfs failure on the second filesystem -> asserts its source survives!
#[test]
fn r4_seam_mixed_fs_held_fat_merge_second_fs_syncfs_failure_preserves_source() {
    for (label, fail_dev) in [("trip-then-sub-fail-sub", 202u64), ("sub-then-trip-fail-trip", 101u64)] {
        let _g = Guard;
        durable::test_reset();
        let d = TestDir::new(&format!("r4-mixed-fat-{label}"));
        let dest = d.dir("dest").canonicalize().unwrap();
        let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
        let sub_dst = d.dir("dest/trip/sub").canonicalize().unwrap();
        let src_top = d.dir("src/trip");
        d.dir("src/trip/sub");
        let src_a = d.file("src/trip/a.txt", "on fat A");
        let src_b = d.file("src/trip/sub/b.txt", "on fat B");

        durable::test_mark_durable(&dest);
        test_force_exdev(true);
        test_set_fake_dev_prefixes(vec![(trip_dst.clone(), 101), (sub_dst.clone(), 202)]);
        test_set_fail_syncfs_dev(Some((fail_dev, EIO)));

        let held = DestDir::recorded(&dest).unwrap();
        let inner = merge_policy(&src_top, held.at(), &trip_dst);
        let cancel = AtomicBool::new(false);
        let (tx, _rx) = channel();
        let settled = AtomicU64::new(0);
        let mut ctx = Durability::begin(&dest);
        ctx.batch_syncfs = true;
        let mut counts = Counts::default();
        let mut steps = Vec::new();

        let err = mergeapply::merge_folder(
            1, &src_top, &held.at().join("trip"), held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
            &settled, &mut ctx, &mut counts,
        )
        .expect_err("syncfs failure on second filesystem must fail the merge batch");
        assert!(err.msg.contains(DIR_UNCONFIRMED), "{label}: expected DIR_UNCONFIRMED, got: {}", err.msg);
        assert_eq!(counts.merged, 0, "{label}: unconfirmed batch must not remove sources");
        assert_eq!(std::fs::read_to_string(&src_a).unwrap(), "on fat A", "{label}: source A must survive");
        assert_eq!(std::fs::read_to_string(&src_b).unwrap(), "on fat B", "{label}: source B must survive");
    }

    // Explicit order check via MergeBatch::land_file_at: (A then B, fail B) and (B then A, fail A).
    for (label, b_first, fail_dev) in [("order-A-then-B-fail-B", false, 202u64), ("order-B-then-A-fail-A", true, 101u64)] {
        let _g = Guard;
        durable::test_reset();
        let d = TestDir::new(&format!("r4-mixed-order-{label}"));
        let dest = d.dir("dest").canonicalize().unwrap();
        let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
        let sub_dst = d.dir("dest/trip/sub").canonicalize().unwrap();
        let src_top = d.dir("src/trip");
        d.dir("src/trip/sub");
        let src_a = d.file("src/trip/a.txt", "fat-A");
        let src_b = d.file("src/trip/sub/b.txt", "fat-B");
        durable::test_mark_durable(&dest);
        test_force_exdev(true);
        test_set_fake_dev_prefixes(vec![(trip_dst.clone(), 101), (sub_dst.clone(), 202)]);
        test_set_fail_syncfs_dev(Some((fail_dev, EIO)));
        let held = DestDir::recorded(&dest).unwrap();
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut carried = 0u64;
        let mut manifest = None;
        let mut ctx = Durability::begin(&dest);
        ctx.batch_syncfs = true;
        let mut steps = Vec::new();
        let mut counts = Counts::default();
        let mut land = mergeapply::LandCtx {
            moving: true, cancel: &cancel, sink: &mut sink, carried: &mut carried,
            manifest: &mut manifest, ctx: &mut ctx, steps: &mut steps,
        };
        let mut batch = crate::backend::movebatch::merge_batch::MergeBatch::new(&src_top);
        let items = if b_first {
            [(&src_b, held.at().join("trip/sub/b.txt"), "trip/sub/b.txt"), (&src_a, held.at().join("trip/a.txt"), "trip/a.txt")]
        } else {
            [(&src_a, held.at().join("trip/a.txt"), "trip/a.txt"), (&src_b, held.at().join("trip/sub/b.txt"), "trip/sub/b.txt")]
        };
        for (src, dst, rel) in items {
            let meta = src.symlink_metadata().unwrap();
            batch.land_file(src, &dst, rel.into(), false, &meta, &mut land, &mut counts).unwrap();
        }
        batch.close(land.steps, land.ctx, &mut counts);
        assert_eq!(durable::test_syncfs_count(), 1, "{label}: first fs confirmed, second fs failed");
        assert_eq!(counts.merged, 0, "{label}: unconfirmed batch removes neither source");
        assert!(counts.failed.iter().any(|m| m.contains(DIR_UNCONFIRMED)), "{label}: {:?}", counts.failed);
        assert_eq!(std::fs::read_to_string(&src_a).unwrap(), "fat-A", "{label}: source A survives");
        assert_eq!(std::fs::read_to_string(&src_b).unwrap(), "fat-B", "{label}: source B survives");
    }
}

// Mid-open peak-fd instrumentation across 70 missing folders during creation and admission,
// plus PinnedDirs cap spill before opening the 65th descriptor.
#[test]
fn r4_seam_peak_open_dir_fds_never_exceed_64_during_creation_and_spill() {
    let _g = Guard;
    let d = TestDir::new("r4-peak-mid-open");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest");
    let mut rel = PathBuf::new();
    for i in 1..=70 {
        rel.push(format!("d{i:02}"));
    }
    std::fs::create_dir_all(dest.join(&rel)).unwrap();
    let file_rel = rel.join("item.txt");
    std::fs::write(dest.join(&file_rel), "deep").unwrap();
    let held = DestDir::recorded(&dest).unwrap();
    let (mut unsynced, mut durable_flag) = (BTreeSet::new(), None);
    let entry = rename_to_home(&held.at().join(&file_rel), &mut unsynced, &mut durable_flag).unwrap().unwrap();
    for i in (1..=70).rev() {
        let mut p = dest.clone();
        for j in 1..=i {
            p.push(format!("d{j:02}"));
        }
        std::fs::remove_dir(&p).unwrap();
    }

    let baseline = durable::test_open_under(&dest);
    test_track_peak_under(Some(dest.clone()));
    let batch = SyncBatch::open();
    restore_from_home(&entry).unwrap().unwrap();
    batch.close().expect("sync batch close");
    let peak = test_take_peak_open().saturating_sub(baseline);
    assert!(peak <= 64, "mid-open peak dir fds during 70-folder creation/admission exceeded 64: {peak}");

    // PinnedDirs: fill 64 slots with trip + 63 unrelated dirs, then touch trip/child via touch_pinned_path.
    let p_dest = d.dir("pdest");
    let trip = d.dir("pdest/trip");
    let child = d.dir("pdest/trip/child");
    let mut others = Vec::with_capacity(63);
    for i in 0..63 {
        others.push(d.dir(&format!("pdest/u{i:02}")));
    }
    durable::test_mark_durable(&p_dest);
    let mut ctx = Durability::begin(&p_dest);
    let p_base = durable::test_open_under(&p_dest);
    test_track_peak_under(Some(p_dest.clone()));
    ctx.touch_pinned_path(&trip, &trip);
    for u in &others {
        ctx.touch_pinned_path(u, u);
    }
    ctx.touch_pinned_path(&child, &child);
    ctx.flush_dirs().expect("flush");
    let p_peak = test_take_peak_open().saturating_sub(p_base);
    assert!(p_peak <= 64, "mid-open peak dir fds in PinnedDirs exceeded 64: {p_peak}");
}

// Structural O(N) scaling check: source_touched stays separate from destination touched,
// and confirmed destination touches retire after each wave flush.
#[test]
fn r4_seam_source_touches_separate_and_confirmed_dest_touches_retire() {
    let _g = Guard;
    let d = TestDir::new("r4-touch-retire");
    let dest = d.dir("dest");
    let dst_dir = d.dir("dest/dst");
    durable::test_mark_durable(&dest);
    let mut ctx = Durability::begin(&dest);
    let mut src_dirs = Vec::with_capacity(200);
    for i in 0..200 {
        let s = d.dir(&format!("src/s{i:03}"));
        ctx.touch_source(&s);
        src_dirs.push(s);
    }
    ctx.touch(&dst_dir);
    durable::test_reset_counts();
    ctx.flush_dirs_for_many(&[dst_dir.join("file.txt")]).expect("wave flush");
    assert_eq!(durable::test_counts().1, 1, "wave flush confirms only dst_dir, never scanning source_touched");
    // Second wave with no new destination touch confirms 0 dirs because dst_dir retired cleanly!
    durable::test_reset_counts();
    ctx.flush_dirs_for_many(&[dst_dir.join("file.txt")]).expect("second wave flush");
    assert_eq!(durable::test_counts().1, 0, "confirmed destination touch must retire after wave flush");
    // Final finish flushes the 200 source directories once.
    durable::test_reset_counts();
    ctx.flush_dirs().expect("final flush");
    assert_eq!(durable::test_counts().1, 200, "final flush settles all 200 source dirs once");
    assert_eq!(ctx.pinned.source_touched_len(), 0, "confirmed source dirs retire on final flush");

    // Verify movebatch::land_move same-device rename routes src.parent() to source_touched (not destination touched).
    let src_dir = d.dir("src_same_mb");
    let src_file = d.file("src_same_mb/f.txt", "body");
    let dst_file = dst_dir.join("f.txt");
    let source_id = ItemIdentity::inspect(&src_file).unwrap();
    let cancel = AtomicBool::new(false);
    let settled = AtomicU64::new(0);
    let (tx, _rx) = channel();
    let mut steps = Vec::new();
    let mut batch = crate::backend::movebatch::MoveBatch::new();
    let mut ctx_mb = Durability::begin(&dest);
    match crate::backend::movebatch::land_move(
        crate::backend::opsreq::TransferItem { id: 1, index: 0, name: "f.txt", src: &src_file, dst: &dst_file, source: source_id },
        &cancel, &tx, &settled, &mut steps, &mut ctx_mb, &mut batch,
    ) {
        crate::backend::movebatch::MoveOutcome::Done(Ok(())) => {}
        _ => panic!("same-device move should complete"),
    }
    assert_eq!(ctx_mb.pinned.source_touched_len(), 1, "same-device source parent routed to source_touched");
    assert!(src_dir.exists());
}
