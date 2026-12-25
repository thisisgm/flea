use super::*;
use crate::backend::{durable, fsinfo, opsprobe};
use std::sync::atomic::AtomicBool;

fn vfat_body_for(dir: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 8:17 / {} rw - vfat /dev/sda1 rw\n",
        dir.display()
    )
}

#[test]
fn a_batch_checks_mount_and_syncs_once_per_phase_not_per_file() {
    let dir = TestDir::new("bulk-counts-local");
    let mut paths = Vec::new();
    let mut new_names = Vec::new();
    for i in 0..20 {
        paths.push(dir.file(&format!("f_{i:02}.txt"), &format!("v{i}")));
        new_names.push(format!("r_{i:02}.txt"));
    }
    let refs: Vec<&PathBuf> = paths.iter().collect();
    let name_refs: Vec<&str> = new_names.iter().map(String::as_str).collect();
    let (items, _) = plan(&strings(&refs), &names(&name_refs)).unwrap();

    durable::test_reset();
    fsinfo::test_reset_statfs();
    let watch = opsprobe::watch(dir.path());
    let (_, result) = execute(items);
    result.unwrap();
    let table_reads = watch.snapshot().table_reads;
    let statfs = fsinfo::statfs_calls();
    let counts = durable::test_counts();
    let touches = durable::test_touch_calls();
    durable::test_reset();

    assert!(
        table_reads <= 1,
        "mount table reads must stay O(1) per batch, got {table_reads}"
    );
    assert!(
        statfs <= 3,
        "statfs lookups must stay O(1) per batch, got {statfs}"
    );
    assert_eq!(counts, (0, 0), "local ext4 batch does not fsync");
    assert_eq!(touches, 0);

    // Durable (vfat) plain batch: one directory sync for all 20 renames.
    let dir_fat = TestDir::new("bulk-counts-fat");
    let mut fat_paths = Vec::new();
    let mut fat_names = Vec::new();
    for i in 0..20 {
        fat_paths.push(dir_fat.file(&format!("p_{i:02}.txt"), &format!("p{i}")));
        fat_names.push(format!("q_{i:02}.txt"));
    }
    let fat_refs: Vec<&PathBuf> = fat_paths.iter().collect();
    let fat_name_refs: Vec<&str> = fat_names.iter().map(String::as_str).collect();
    let (items, _) = plan(&strings(&fat_refs), &names(&fat_name_refs)).unwrap();

    durable::test_reset();
    durable::test_mark_durable(dir_fat.path());
    durable::test_set_fake_mountinfo(Some(&vfat_body_for(dir_fat.path())));
    fsinfo::test_reset_statfs();
    let watch = opsprobe::watch(dir_fat.path());
    let (_, result) = execute(items);
    result.unwrap();
    let fat_reads = watch.snapshot().table_reads;
    let fat_statfs = fsinfo::statfs_calls();
    let fat_counts = durable::test_counts();
    let fat_touches = durable::test_touch_calls();
    durable::test_reset();

    assert!(fat_reads <= 1, "fat mount table reads got {fat_reads}");
    assert!(fat_statfs <= 3, "fat statfs got {fat_statfs}");
    assert_eq!(fat_counts, (0, 1), "plain durable batch syncs folder once");
    assert_eq!(fat_touches, 1, "plain durable batch touches folder once");

    // Durable (vfat) swap batch (10 pairs = 40 moves): two syncs (staging + final).
    let dir_swap = TestDir::new("bulk-counts-swap");
    let mut swap_paths = Vec::new();
    let mut swap_names = Vec::new();
    for i in 0..20 {
        swap_paths.push(dir_swap.file(&format!("s_{i:02}.txt"), &format!("s{i}")));
        swap_names.push(format!("s_{:02}.txt", i ^ 1));
    }
    let swap_refs: Vec<&PathBuf> = swap_paths.iter().collect();
    let swap_name_refs: Vec<&str> = swap_names.iter().map(String::as_str).collect();
    let (items, _) = plan(&strings(&swap_refs), &names(&swap_name_refs)).unwrap();

    durable::test_reset();
    durable::test_mark_durable(dir_swap.path());
    durable::test_set_fake_mountinfo(Some(&vfat_body_for(dir_swap.path())));
    fsinfo::test_reset_statfs();
    let watch = opsprobe::watch(dir_swap.path());
    let (_, result) = execute(items);
    result.unwrap();
    let swap_reads = watch.snapshot().table_reads;
    let swap_counts = durable::test_counts();
    let swap_touches = durable::test_touch_calls();
    durable::test_reset();

    assert!(swap_reads <= 1, "swap mount table reads got {swap_reads}");
    assert_eq!(
        swap_counts,
        (0, 2),
        "swap durable batch syncs once per phase"
    );
    assert_eq!(swap_touches, 1, "swap durable batch touches folder once");
    for i in 0..20 {
        let got = std::fs::read_to_string(dir_swap.join(&format!("s_{i:02}.txt"))).unwrap();
        assert_eq!(got, format!("s{}", i ^ 1));
    }

    // Durable 10-cycle: two syncs total and all contents rotated.
    let dir_cyc = TestDir::new("bulk-counts-cycle");
    let mut cyc_paths = Vec::new();
    let mut cyc_names = Vec::new();
    for i in 0..10 {
        cyc_paths.push(dir_cyc.file(&format!("c_{i:02}.txt"), &format!("c{i}")));
        cyc_names.push(format!("c_{:02}.txt", (i + 1) % 10));
    }
    let cyc_refs: Vec<&PathBuf> = cyc_paths.iter().collect();
    let cyc_name_refs: Vec<&str> = cyc_names.iter().map(String::as_str).collect();
    let (items, _) = plan(&strings(&cyc_refs), &names(&cyc_name_refs)).unwrap();

    durable::test_reset();
    durable::test_mark_durable(dir_cyc.path());
    durable::test_set_fake_mountinfo(Some(&vfat_body_for(dir_cyc.path())));
    let (_, result) = execute(items);
    result.unwrap();
    let cyc_counts = durable::test_counts();
    durable::test_reset();

    assert_eq!(
        cyc_counts,
        (0, 2),
        "cycle durable batch syncs once per phase"
    );
    for i in 0..10 {
        let got = std::fs::read_to_string(dir_cyc.join(&format!("c_{i:02}.txt"))).unwrap();
        assert_eq!(got, format!("c{}", (i + 9) % 10));
    }
}

#[test]
fn a_mid_batch_failure_syncs_landed_moves_before_returning_error() {
    // Plain batch failing on the first move: nothing landed, nothing synced.
    let dir0 = TestDir::new("bulk-fail-first");
    let a = dir0.file("a.txt", "aaa");
    let b = dir0.file("b.txt", "bbb");
    let (items, _) = plan(&strings(&[&a, &b]), &names(&["x.txt", "y.txt"])).unwrap();
    dir0.file("x.txt", "taken");

    durable::test_reset();
    durable::test_mark_durable(dir0.path());
    let (steps, result) = execute(items);
    let counts = durable::test_counts();
    durable::test_reset();
    assert!(result.is_err());
    assert!(steps.is_empty());
    assert_eq!(counts, (0, 0), "no sync when zero moves landed");

    // Plain batch failing on the second move: the first move is synced before the error.
    let dir1 = TestDir::new("bulk-fail-second");
    let a = dir1.file("a.txt", "aaa");
    let b = dir1.file("b.txt", "bbb");
    let (items, _) = plan(&strings(&[&a, &b]), &names(&["x.txt", "y.txt"])).unwrap();
    dir1.file("y.txt", "taken");

    durable::test_reset();
    durable::test_mark_durable(dir1.path());
    let (steps, result) = execute(items);
    let counts = durable::test_counts();
    durable::test_reset();
    assert!(result.is_err());
    assert_eq!(steps.len(), 1);
    assert_eq!(counts, (0, 1), "landed first move synced before error");

    // Chain failing after two Phase-2 moves: Phase-1 sync + Phase-2 pre-error sync.
    let dir2 = TestDir::new("bulk-fail-phase2");
    let a = dir2.file("a.txt", "aaa");
    let b = dir2.file("b.txt", "bbb");
    let c = dir2.file("c.txt", "ccc");
    let (items, _) = plan(
        &strings(&[&a, &b, &c]),
        &names(&["b.txt", "x.txt", "y.txt"]),
    )
    .unwrap();
    dir2.file("y.txt", "taken");

    durable::test_reset();
    durable::test_mark_durable(dir2.path());
    let (steps, result) = execute(items);
    let counts = durable::test_counts();
    durable::test_reset();
    assert!(result.is_err());
    assert_eq!(steps.len(), 3);
    assert_eq!(counts, (0, 2), "both phases synced before error");
}

struct SyncCheckWriter {
    buf: Vec<u8>,
    expected_dir_syncs: usize,
    counts_at_first_write: Option<(usize, usize)>,
}

impl SyncCheckWriter {
    fn new(expected_dir_syncs: usize) -> Self {
        Self { buf: Vec::new(), expected_dir_syncs, counts_at_first_write: None }
    }
}

impl Write for SyncCheckWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if !bytes.is_empty() && self.counts_at_first_write.is_none() {
            let counts = durable::test_counts();
            assert!(
                counts.1 >= self.expected_dir_syncs,
                "folder sync must complete before reply write: expected >= {}, got {:?}",
                self.expected_dir_syncs,
                counts
            );
            self.counts_at_first_write = Some(counts);
        }
        self.buf.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

#[test]
fn a_durable_batch_syncs_before_the_reply_and_roundtrips_undo_redo() {
    let dir = TestDir::new("bulk-durable-reply");
    let a = dir.file("a.txt", "aaa");
    let b = dir.file("b.txt", "bbb");
    let c = dir.file("c.txt", "ccc");
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ops = crate::backend::opsdispatch::Ops::new(tx.clone());
    let cancel = AtomicBool::new(false);

    // Plain durable batch through do_bulkrename: 1 sync before reply, undo + redo exact.
    durable::test_reset();
    durable::test_mark_durable(dir.path());
    let mut out = SyncCheckWriter::new(1);
    do_bulkrename(&mut out, &mut ops, strings(&[&a, &b, &c]), names(&["x.txt", "y.txt", "z.txt"]));
    let plain_counts = durable::test_counts();
    durable::test_reset();
    assert_eq!(String::from_utf8(out.buf).unwrap(), "{\"t\":\"bulkrenamed\",\"ok\":3,\"unchanged\":0}\n");
    assert_eq!(out.counts_at_first_write, Some((0, 1)));
    assert_eq!(plain_counts, (0, 1));
    assert_eq!(ops.journal.undo().unwrap(), "bulkrename");
    assert_eq!(listing(&dir), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(ops.journal.redo(1, &cancel, &tx).unwrap(), "bulkrename");
    assert_eq!(listing(&dir), ["x.txt", "y.txt", "z.txt"]);
}

#[test]
fn a_durable_cycle_syncs_before_the_reply_and_roundtrips_undo() {
    let dir = TestDir::new("bulk-durable-cycle-reply");
    let a = dir.file("a.txt", "aaa");
    let b = dir.file("b.txt", "bbb");
    let c = dir.file("c.txt", "ccc");
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ops = crate::backend::opsdispatch::Ops::new(tx.clone());
    let cancel = AtomicBool::new(false);

    // 3-cycle durable batch through do_bulkrename: 2 syncs before reply, undo exact.
    durable::test_reset();
    durable::test_mark_durable(dir.path());
    let mut out = SyncCheckWriter::new(2);
    do_bulkrename(&mut out, &mut ops, strings(&[&a, &b, &c]), names(&["b.txt", "c.txt", "a.txt"]));
    let cyc_counts = durable::test_counts();
    durable::test_reset();
    assert_eq!(String::from_utf8(out.buf).unwrap(), "{\"t\":\"bulkrenamed\",\"ok\":3,\"unchanged\":0}\n");
    assert_eq!(out.counts_at_first_write, Some((0, 2)));
    assert_eq!(cyc_counts, (0, 2));
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "ccc");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(&c).unwrap(), "bbb");
    assert_eq!(ops.journal.undo().unwrap(), "bulkrename");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "bbb");
    assert_eq!(std::fs::read_to_string(&c).unwrap(), "ccc");
    // Staged cycles keep the same redo refusal as main because the temp step path is gone.
    let redo_err = ops.journal.redo(1, &cancel, &tx).unwrap_err();
    assert!(redo_err.path.contains(".flea-bulk-"), "unexpected redo error: {:?}", redo_err);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "bbb");
    assert_eq!(std::fs::read_to_string(&c).unwrap(), "ccc");
}

#[test]
fn a_folder_replaced_between_phases_is_noticed_and_untouched() {
    let root = TestDir::new("bulk-folder-replaced");
    let work = root.dir("work");
    let old = root.join("work-old");
    let a = work.join("a.txt");
    let b = work.join("b.txt");
    std::fs::write(&a, "aaa").unwrap();
    std::fs::write(&b, "bbb").unwrap();
    // Chain: b.txt stages in Phase 1 while a.txt stays unstaged until Phase 2.
    let (items, _) = plan(&strings(&[&a, &b]), &names(&["b.txt", "c.txt"])).unwrap();

    durable::test_reset();
    durable::test_mark_durable(&work);
    let (steps, result) = execute_with(
        items,
        || {
            std::fs::rename(&work, &old).unwrap();
            std::fs::create_dir(&work).unwrap();
            std::fs::write(work.join("a.txt"), "decoy").unwrap();
        },
        folder_identity,
    );
    let counts = durable::test_counts();
    durable::test_reset();

    let error = result.expect_err("a folder replaced between phases must refuse Phase 2");
    assert_eq!(error.path, work.to_string_lossy());
    assert!(
        error.msg.contains(".flea-bulk-"),
        "error names the stranded temp: {}",
        error.msg
    );
    assert_eq!(steps.len(), 1, "only Phase 1 staging landed: {:?}", steps);
    assert_eq!(counts, (0, 1), "Phase 1 was synced before the refusal");
    assert_eq!(
        std::fs::read_to_string(work.join("a.txt")).unwrap(),
        "decoy",
        "the replacement folder was never touched"
    );
    assert!(!work.join("b.txt").exists());
    assert_eq!(std::fs::read_to_string(old.join("a.txt")).unwrap(), "aaa");
}

#[test]
fn a_folder_birth_time_shift_with_held_inode_still_completes() {
    use std::os::unix::fs::MetadataExt;
    let dir = TestDir::new("bulk-folder-btime-shift");
    let a = dir.file("a.txt", "aaa");
    let b = dir.file("b.txt", "bbb");
    let (items, _) = plan(&strings(&[&a, &b]), &names(&["b.txt", "a.txt"])).unwrap();

    let (dev, ino, kind, len, mtime, changed, born) =
        folder_identity(dir.path()).unwrap().to_parts();
    let shifted_born = match born {
        Some((sec, nsec)) => Some((sec.wrapping_add(1), nsec)),
        None => Some((1, 0)),
    };

    // Staged swap: O_PATH stays open across phases, and a birth-time shift (overlayfs copy-up)
    // completes Phase 2 with no stranded temps.
    let mut held_open = false;
    let (steps, result) = execute_with(
        items,
        || {
            held_open = std::fs::read_dir("/proc/self/fd").unwrap().flatten().any(|entry| {
                std::fs::metadata(entry.path())
                    .is_ok_and(|meta| meta.dev() == dev && meta.ino() == ino)
            });
        },
        |path| {
            let (d, i, k, l, m, c, _) = folder_identity(path)?.to_parts();
            Ok(ItemIdentity::from_parts(d, i, k, l, m, c, shifted_born))
        },
    );
    assert!(held_open, "execute_with must hold the folder open across phases");
    let ok = result.expect("birth-time-only shift on the same held folder must complete Phase 2");
    assert_eq!(ok, 4);
    assert_eq!(steps.len(), 4);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "bbb");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "aaa");
    assert_eq!(listing(&dir), ["a.txt", "b.txt"]);

    // Direct check: same (dev, ino, kind) with differing birth times passes; any part change fails.
    let older = ItemIdentity::from_parts(dev, ino, kind, len, mtime, changed, Some((100, 0)));
    let newer = ItemIdentity::from_parts(dev, ino, kind, len, mtime, changed, Some((101, 0)));
    assert!(!older.same_item(&newer), "same_item rejects birth-time change");
    assert!(same_held_folder(&older, &newer), "held folder allows birth-time-only shift");
    assert!(!same_held_folder(
        &older,
        &ItemIdentity::from_parts(dev + 1, ino, kind, len, mtime, changed, Some((100, 0))),
    ));
    assert!(!same_held_folder(
        &older,
        &ItemIdentity::from_parts(dev, ino + 1, kind, len, mtime, changed, Some((100, 0))),
    ));
    assert!(!same_held_folder(
        &older,
        &ItemIdentity::from_parts(dev, ino, 0o100000, len, mtime, changed, Some((100, 0))),
    ));
}
