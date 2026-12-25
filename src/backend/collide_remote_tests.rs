// Deterministic regression tests for remote paste/merge conflict checks: target-ask counts, silent mounts, and missed-index safety.
use super::*;
use crate::backend::{gvfslist, gvfsroot, iomount, merge, opsprobe, opsreq, testdir::TestDir};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, mpsc::channel, Mutex};

static ASK_WATCH: Mutex<Vec<(PathBuf, u64, u64)>> = Mutex::new(Vec::new());

pub(super) fn note_target_ask(path: &Path) {
    for (root, asks, _) in ASK_WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter_mut()
    {
        if path.starts_with(root) {
            *asks += 1;
        }
    }
}

pub(super) fn note_dir_read(path: &Path) {
    for (root, _, reads) in ASK_WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter_mut()
    {
        if path.starts_with(root) {
            *reads += 1;
        }
    }
}

pub(super) struct AskWatch(PathBuf);

impl AskWatch {
    pub(super) fn on(root: &Path) -> Self {
        ASK_WATCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((root.to_path_buf(), 0, 0));
        Self(root.to_path_buf())
    }
    pub(super) fn counts(&self) -> (u64, u64) {
        ASK_WATCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(r, _, _)| *r == self.0)
            .map(|(_, a, d)| (*a, *d))
            .unwrap_or((0, 0))
    }
}

impl Drop for AskWatch {
    fn drop(&mut self) {
        ASK_WATCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(r, _, _)| *r != self.0);
    }
}

pub(super) fn sshfs_table(remote_root: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs user@srv:/share rw\n",
        remote_root.display()
    )
}

pub(super) fn owned_paths(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.exact_text().into_owned()).collect()
}

#[test]
fn empty_remote_target_reads_folder_once_with_zero_per_file_target_asks() {
    let d = TestDir::new("collide-rem-empty");
    d.dir("src");
    let dst = d.dir("remote");
    let files: Vec<PathBuf> = (0..50)
        .map(|i| d.file(&format!("src/f{i:03}.txt"), "x"))
        .collect();
    let _body = iomount::test_hold_body(sshfs_table(&dst));
    let ask_watch = AskWatch::on(&dst);
    iomount::test_reset();
    let (q, shown, mergeable) = ask_with_mergeable(
        1,
        &owned_paths(&files),
        &dst.exact_text(),
        None,
        iomount::mount_snapshot().ok(),
    );
    let (target_asks, dir_reads) = ask_watch.counts();
    assert!(q.seen.is_empty() && q.twins.is_empty() && shown.is_empty() && !mergeable);
    assert_eq!(dir_reads, 1, "reads the remote target folder once");
    assert_eq!(
        target_asks, 0,
        "empty remote target asks zero per-file identities"
    );
    assert!(iomount::test_calls() <= 4, "got {}", iomount::test_calls());
}

#[test]
fn remote_target_asks_only_exact_case_unicode_link_nonutf8_and_dir_candidates() {
    let d = TestDir::new("collide-rem-filter");
    d.dir("src");
    let dst = d.dir("remote");
    d.file("remote/hit.txt", "old");
    d.file("remote/Case.txt", "case");
    d.file("remote/cafe\u{0301}.txt", "nfd");
    d.dir("remote/dir");
    std::os::unix::fs::symlink("/no/such/target", dst.join("dangling.lnk")).unwrap();

    let mut files: Vec<PathBuf> = (0..14)
        .map(|i| d.file(&format!("src/absent_{i:02}.txt"), "x"))
        .collect();
    files.push(d.file("src/hit.txt", "new"));
    files.push(d.file("src/case.txt", "case-twin"));
    files.push(d.file("src/caf\u{00e9}.txt", "nfc-twin"));
    files.push(d.file("src/dangling.lnk", "link-hit"));
    files.push(d.dir("src/dir"));
    let raw_src = d.dir("src").join(OsStr::from_bytes(b"bad_\xff.bin"));
    std::fs::write(&raw_src, "raw").unwrap();
    files.push(raw_src);

    let _body = iomount::test_hold_body(sshfs_table(&dst));
    let ask_watch = AskWatch::on(&dst);
    let (q, shown, mergeable) = ask_with_mergeable(
        2,
        &owned_paths(&files),
        &dst.exact_text(),
        None,
        iomount::mount_snapshot().ok(),
    );
    assert_eq!(ask_watch.counts(), (6, 1));
    assert!(mergeable && q.seen.len() == 3 && shown.len() == 3);
}

#[test]
fn single_file_and_oversized_remote_target_skip_dir_read() {
    let d = TestDir::new("collide-rem-one");
    d.dir("src");
    let dst = d.dir("remote");
    for i in 0..20 {
        d.file(&format!("remote/other_{i:02}.txt"), "x");
    }
    let one = d.file("src/only.txt", "x");
    let _body = iomount::test_hold_body(sshfs_table(&dst));
    let ask_watch = AskWatch::on(&dst);
    let (q, shown, mergeable) = ask_with_mergeable(
        3,
        &owned_paths(&[one]),
        &dst.exact_text(),
        None,
        iomount::mount_snapshot().ok(),
    );
    assert!(q.seen.is_empty() && shown.is_empty() && !mergeable && ask_watch.counts() == (1, 0));
    let table = Table::read(&dst);
    let ask_big = AskWatch::on(&dst);
    assert!(matches!(
        names::read_remote_names(&dst, Some(2 * 1024 * 1024), 200, &table),
        Ok(None)
    ));
    assert_eq!(
        ask_big.counts().1,
        0,
        "oversized sshfs folder skips dir read"
    );
}

#[test]
fn local_target_runs_single_pass_with_no_dir_read() {
    let d = TestDir::new("collide-local-single");
    d.dir("src");
    let dst = d.dir("local");
    let files: Vec<PathBuf> = (0..50)
        .map(|i| d.file(&format!("src/f{i:03}.txt"), "x"))
        .collect();
    let ask_watch = AskWatch::on(&dst);
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (db, icons) = (
        Arc::new(crate::backend::mime::Db::load()),
        Arc::new(crate::backend::icons::Names::load()),
    );
    ask_beside(
        &mut ops,
        4,
        0,
        owned_paths(&files),
        &dst.exact_text(),
        None,
        (&db, &icons),
    );
    let _ = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(ask_watch.counts(), (50, 0));
}

#[test]
fn remote_merge_reads_each_target_folder_once_and_reuses_identities_in_combine() {
    let d = TestDir::new("merge-rem-counts");
    let dst = d.dir("remote");
    let src_trip = d.dir("src/trip");
    d.dir("src/trip/sub");
    d.dir("remote/trip/sub");
    for i in 0..40 {
        d.file(&format!("src/trip/f{i:02}.txt"), "new");
    }
    for i in 0..20 {
        d.file(&format!("src/trip/sub/s{i:02}.txt"), "new");
    }
    d.file("remote/trip/f00.txt", "old");
    d.file("remote/trip/f01.txt", "old");
    d.file("remote/trip/sub/s00.txt", "old");

    let _body = iomount::test_hold_body(sshfs_table(&dst));
    let ask_watch = AskWatch::on(&dst);
    let watch = opsprobe::watch(&dst);
    let found = merge::walk(&owned_paths(&[src_trip]), &dst, None);
    let (walk_asks, walk_reads) = ask_watch.counts();
    let after_walk = watch.snapshot();
    assert_eq!((found.len(), walk_asks, walk_reads), (3, 5, 2));

    let q = Question {
        id: 5,
        dest: dst.clone(),
        seen: HashMap::new(),
        twins: HashSet::new(),
        menu: None,
        fat: None,
    };
    let combined = merge::combine(q, found);
    assert_eq!(combined.seen.len(), 3);
    assert_eq!(watch.snapshot().table_reads, after_walk.table_reads);
    assert_eq!(ask_watch.counts().0, walk_asks);
}

#[test]
fn silent_remote_source_or_target_answers_bounded_while_local_folder_opens() {
    let d = TestDir::new("collide-silent-mounts");
    let local = d.dir("local");
    let local_file = d.file("local/live.txt", "ok");
    let rem_src = d.dir("rem_src");
    let rem_src_dir = d.dir("rem_src/trip");
    let rem_src_file = d.file("rem_src/trip/a.txt", "src");
    let rem_dst = d.dir("rem_dst");
    d.dir("rem_dst/trip");
    let local_trip = d.dir("local_src/trip");
    d.file("local_src/trip/a.txt", "loc");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs u@s:/src rw\n31 1 0:46 / {} rw - fuse.sshfs u@s:/dst rw\n",
        rem_src.display(),
        rem_dst.display()
    );
    let _body = iomount::test_hold_body(body);

    let _stuck = iomount::test_hold_stuck(rem_src.clone());
    let (q, shown, m) = ask_with_mergeable(
        10,
        &owned_paths(std::slice::from_ref(&rem_src_file)),
        &local.exact_text(),
        None,
        iomount::mount_snapshot().ok(),
    );
    assert!(q.seen.is_empty() && shown.is_empty() && !m && local_file.symlink_metadata().is_ok());
    assert!(merge::walk(&owned_paths(&[rem_src_dir]), &local, None).is_empty());
    drop(_stuck);
    let _stuck = iomount::test_hold_stuck(rem_dst.clone());
    let (q, shown, m) = ask_with_mergeable(
        11,
        &owned_paths(std::slice::from_ref(&local_file)),
        &rem_dst.exact_text(),
        None,
        iomount::mount_snapshot().ok(),
    );
    assert!(q.seen.is_empty() && shown.is_empty() && !m && std::fs::read_dir(&local).is_ok());
    assert!(merge::walk(&owned_paths(&[local_trip]), &rem_dst, None).is_empty());
}

#[test]
fn a_file_missed_by_collisions_is_never_silently_replaced_on_transfer() {
    let d = TestDir::new("collide-missed-safe");
    d.dir("src");
    let src = d.file("src/a.txt", "incoming");
    let dst = d.dir("dst");
    let existing = d.file("dst/a.txt", "keep-me");
    for choice in ["refuse", "replace"] {
        let empty_q = Question {
            id: 7,
            dest: dst.clone(),
            seen: HashMap::new(),
            twins: HashSet::new(),
            menu: None,
            fat: None,
        };
        let policy = Ask {
            word: Some(choice.to_string()),
            id: 7,
            inner: None,
            fat: None,
        }
        .policy(Some(empty_q), &dst)
        .for_batch(&owned_paths(std::slice::from_ref(&src)));
        let (tx, rx) = channel();
        opsreq::run_transfer_checked(
            1,
            false,
            owned_paths(std::slice::from_ref(&src)),
            dst.clone(),
            Arc::new(AtomicBool::new(false)),
            tx,
            opsreq::TransferChecks {
                selection: None,
                destination: None,
                collision: policy,
            },
        );
        let failed = rx
            .iter()
            .find_map(|m| match m {
                opsreq::OpMsg::TransferDone { failed, .. } => Some(failed),
                _ => None,
            })
            .unwrap_or(0);
        assert_eq!(
            failed, 1,
            "choice={choice} must refuse an unseen existing file"
        );
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "keep-me");
    }
}

#[test]
fn fold_key_catches_pairs_casefold_misses_and_gvfs_uses_searchread_gvfs() {
    assert_eq!(names::fold_key("A.txt"), names::fold_key("a.txt"));
    assert_eq!(
        names::fold_key("caf\u{00e9}.txt"),
        names::fold_key("cafe\u{0301}.txt")
    );
    assert_eq!(
        names::fold_key("CAF\u{00c9}.TXT"),
        names::fold_key("cafe\u{0301}.txt")
    );
    assert_eq!(
        names::fold_key("Stra\u{00df}e.txt"),
        names::fold_key("STRASSE.txt")
    );
    assert_eq!(
        names::fold_key("\u{03c2}.txt"),
        names::fold_key("\u{03a3}.txt")
    );
    assert_eq!(names::fold_key("\u{212a}.txt"), names::fold_key("k.txt"));
    assert_eq!(names::fold_key("\u{0130}.txt"), names::fold_key("i.txt"));
    assert_eq!(
        names::fold_key("\u{fb01}le.txt"),
        names::fold_key("file.txt")
    );

    let d = TestDir::new("collide-gvfs-gio");
    let bridge = d.dir("gvfs");
    let share = d.dir("gvfs/smb-share:server=nas,share=data");
    let fake = d.script(
        "fake-gio",
        "#!/bin/sh\nprintf 'smb://nas/data/sp%%20ace.txt\\t4\\t(regular)\\t\\nsmb://nas/data/CaseTest.txt\\t4\\t(regular)\\t\\nsmb://nas/data/cafe%%CC%%81.txt\\t4\\t(regular)\\t\\n'\n",
    );
    gvfslist::set_test_gio_bin(Some(fake.to_string_lossy().into_owned()));
    let table = Table::of(
        format!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:47 / {} rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
            bridge.display()
        ),
        &share,
    );
    gvfsroot::with_test_bridge(&bridge.to_string_lossy(), || {
        let Ok(Some(index)) = names::read_remote_names(&share, Some(0), 5, &table) else {
            panic!("expected indexed gvfs read");
        };
        assert!(index.may_contain(OsStr::new("sp ace.txt"), &share.join("sp ace.txt"), &table));
        assert!(index.may_contain(
            OsStr::new("casetest.txt"),
            &share.join("casetest.txt"),
            &table
        ));
        assert!(index.may_contain(
            OsStr::new("caf\u{00e9}.txt"),
            &share.join("caf\u{00e9}.txt"),
            &table
        ));
        assert!(index.may_contain(
            OsStr::new("ABCDEF~1.TXT"),
            &share.join("ABCDEF~1.TXT"),
            &table
        ));
        assert!(!index.may_contain(OsStr::new("absent.txt"), &share.join("absent.txt"), &table));
    });
    gvfslist::set_test_gio_bin(None);
}
