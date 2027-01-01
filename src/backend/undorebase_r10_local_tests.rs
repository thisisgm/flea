// Local journal redo capture completeness tests: bounded ordered retry on transient
// missing/truncated/0400 manifests and fail-closed exhaustion preserving landed undo and moves.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::trashmanifest::Manifest;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undoprobe;
use std::fs::{File, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

fn listed_copy(files: Vec<String>, dest: PathBuf, history: PathBuf) -> Entry {
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: None,
        collision: Policy::default(),
    };
    run_transfer_listed(
        1,
        false,
        files,
        dest,
        AtomicBool::new(false).into(),
        tx,
        checks,
        Some(history),
    );
    rx.iter()
        .find_map(|msg| match msg {
            OpMsg::TransferDone { entry, .. } => Some(entry),
            _ => None,
        })
        .unwrap()
}

fn list_path_of(entry: &Entry) -> PathBuf {
    let Step::Copied { from, .. } = &entry.steps[0] else {
        panic!("expected listed copy step");
    };
    from.clone()
}

fn read_first_list_source(step: &Step) -> ItemIdentity {
    let mut reader = list::List::open(step).unwrap();
    let Step::Copied { source, .. } = reader.next().unwrap().unwrap() else {
        panic!("expected copied list item");
    };
    source
}

fn truncate_last_record_boundary(full: &[u8]) -> &[u8] {
    assert!(full.len() >= 16);
    let last_len = u64::from_le_bytes(full[full.len() - 8..].try_into().unwrap()) as usize;
    let cut = 16 + last_len;
    assert!(full.len() > cut);
    let lead_len = u64::from_le_bytes(
        full[full.len() - cut..full.len() - cut + 8]
            .try_into()
            .unwrap(),
    ) as usize;
    assert_eq!(lead_len, last_len);
    &full[..full.len() - cut]
}

fn count_raw_payload_frames(path: &Path) -> usize {
    let file = File::open(path).unwrap();
    let len = file.metadata().unwrap().len();
    let manifest = Manifest::over(file, len);
    let (mut reader, mut at) = (manifest.records().reader(), 0);
    assert!(reader.next(&mut at).unwrap().is_some());
    let mut frames = 0usize;
    while reader.next(&mut at).unwrap().is_some() {
        frames += 1;
    }
    frames
}

fn ensure_distinct_ctime(dir: &Path, prev: &ItemIdentity) {
    let prev_c = prev.to_parts().5;
    let probe = dir.join(".tick_r10");
    for _ in 0..200 {
        let _ = std::fs::write(&probe, "t");
        if let Ok(now) = ItemIdentity::inspect(&probe)
            && now.to_parts().5 != prev_c
        {
            let _ = std::fs::remove_file(&probe);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_file(&probe);
}

fn apply_persistent_fault(path: &Path, mode0400: bool) {
    if mode0400 {
        std::fs::set_permissions(path, Permissions::from_mode(0o400)).unwrap();
    } else {
        let full = std::fs::read(path).unwrap();
        std::fs::write(path, truncate_last_record_boundary(&full)).unwrap();
        assert_eq!(count_raw_payload_frames(path), 599);
    }
}

fn setup_local_copy_case(
    tag: &str,
) -> (
    TestDir,
    PathBuf,
    PathBuf,
    PathBuf,
    File,
    ItemIdentity,
    Entry,
    Journal,
) {
    let root = TestDir::new(tag);
    let history = root.join("history");
    let dir_a = root.dir("A");
    let dst = root.dir("dst");
    let alias = root.join("alias");
    symlink(&dir_a, &alias).unwrap();

    // Pure local journal without attach_test_shared.
    let mut journal = Journal::new();
    let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
    // Hold an open read fd so recreating A/f0000 allocates a distinct inode.
    let keep_ino = File::open(&file_a).unwrap();
    journal.push(Entry {
        op: "newfile".into(),
        steps: vec![Step::MadeFile {
            path: file_a.clone(),
            identity: f0.clone(),
        }],
    });
    let mut paths = vec![alias.join("f0000").to_string_lossy().into_owned()];
    for n in 1..600 {
        root.file(&format!("A/f{n:04}"), "x");
        paths.push(
            alias
                .join(format!("f{n:04}"))
                .to_string_lossy()
                .into_owned(),
        );
    }
    let copy_entry = listed_copy(paths, dst.clone(), history);
    let list_path = list_path_of(&copy_entry);
    journal.push(copy_entry.clone());
    journal.undo().unwrap();
    journal.undo().unwrap();
    assert!(!file_a.exists());
    assert!(!dst.join("f0000").exists());
    assert_eq!(read_first_list_source(&copy_entry.steps[0]), f0);
    (
        root, file_a, dst, list_path, keep_ino, f0, copy_entry, journal,
    )
}

#[derive(Clone, Copy)]
enum TransientFault {
    Missing,
    Truncated599,
    Mode0400,
}

fn run_local_transient_case(tag: &str, fault: TransientFault) {
    let (root, file_a, dst, list_path, _keep_ino, f0, copy_entry, mut journal) =
        setup_local_copy_case(tag);
    let parked = root.join("parked_list");
    match fault {
        TransientFault::Missing => std::fs::rename(&list_path, &parked).unwrap(),
        TransientFault::Truncated599 => {
            std::fs::rename(&list_path, &parked).unwrap();
            let full = std::fs::read(&parked).unwrap();
            std::fs::write(&list_path, truncate_last_record_boundary(&full)).unwrap();
            assert_eq!(count_raw_payload_frames(&list_path), 599);
        }
        TransientFault::Mode0400 => {
            std::fs::set_permissions(&list_path, Permissions::from_mode(0o400)).unwrap();
        }
    }

    let list_for_hook = list_path.clone();
    let parked_for_hook = parked.clone();
    undoprobe::reset();
    let _hook = undoprobe::on_list_lstat(move |prior| {
        if prior == 1 {
            match fault {
                TransientFault::Missing | TransientFault::Truncated599 => {
                    std::fs::rename(&parked_for_hook, &list_for_hook).unwrap();
                }
                TransientFault::Mode0400 => {
                    std::fs::set_permissions(&list_for_hook, Permissions::from_mode(0o600))
                        .unwrap();
                }
            }
        }
    });

    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    assert_eq!(journal.redo(1, &cancel, &tx).unwrap(), "newfile");
    let counts = undoprobe::snapshot();
    drop(_hook);

    let f1 = ItemIdentity::inspect(&file_a).unwrap();
    assert_ne!(f1, f0);
    assert_eq!(journal.len(), 1);
    assert_eq!(journal.redo_info().unwrap().0, "copy");
    assert_eq!(
        read_first_list_source(&copy_entry.steps[0]),
        f1,
        "{tag}: local capture must retry after transient incomplete scan and update list source to F1"
    );
    assert_eq!(
        counts.list_lstats, 3,
        "{tag}: expected 1 failed capture open + 1 retried capture open + 1 rebase open"
    );
    assert_eq!(
        journal.redo(2, &cancel, &tx).unwrap(),
        "copy",
        "{tag}: second local redo must succeed after transient capture recovery"
    );
    assert!(dst.join("f0000").exists());
    assert_eq!(journal.len(), 2);
}

#[test]
fn r10_local_transient_missing_manifest_retries_and_redoes() {
    run_local_transient_case("undorebase-r10-local-missing", TransientFault::Missing);
}

#[test]
fn r10_local_transient_boundary_truncation_retries_and_redoes() {
    run_local_transient_case(
        "undorebase-r10-local-trunc599",
        TransientFault::Truncated599,
    );
}

#[test]
fn r10_local_transient_0400_manifest_retries_and_redoes() {
    run_local_transient_case("undorebase-r10-local-mode0400", TransientFault::Mode0400);
}

#[test]
fn r10_local_persistent_capture_exhaustion_clears_redo_and_keeps_undo() {
    for mode0400 in [true, false] {
        // Part A: Pure recreated persistent exhaustion verifies exact 3 bounded capture attempts.
        {
            let (_root, _file_a, dst, list_path, _keep_ino, _f0, _copy_entry, mut journal) =
                setup_local_copy_case("undorebase-r10-local-exhaust-pure");
            apply_persistent_fault(&list_path, mode0400);

            let cancel = AtomicBool::new(false);
            let (tx, _rx) = channel();
            undoprobe::reset();
            assert_eq!(journal.redo(1, &cancel, &tx).unwrap(), "newfile");
            assert_eq!(
                undoprobe::snapshot().list_lstats,
                3,
                "mode0400={mode0400}: local capture must attempt exactly 3 scans and skip patching on exhaustion"
            );
            assert_eq!(journal.len(), 1);
            assert_eq!(
                journal.redo_info().unwrap_err().msg,
                "there is nothing to redo"
            );
            assert!(!dst.join("f0000").exists());
        }

        // Part B: Persistent exhaustion with concurrent move changes preserves landed undo,
        // applies move-only updates to a separate valid known undo list, and clears pending redos.
        let root = TestDir::new("undorebase-r10-local-exhaust-move");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dst_undo = root.dir("dst_undo");
        let dst_redo = root.dir("dst_redo");
        let moved_dir = root.dir("moved");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        let mut journal = Journal::new();
        let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        let _keep_ino = File::open(&file_a).unwrap();
        let mv_src = root.file("A/mv0000", "mv");
        let mut undo_paths = vec![mv_src.to_string_lossy().into_owned()];
        let mut redo_paths = vec![alias.join("f0000").to_string_lossy().into_owned()];
        for n in 1..600 {
            let p = root.file(&format!("A/g{n:04}"), "y");
            undo_paths.push(p.to_string_lossy().into_owned());
            redo_paths.push(
                alias
                    .join(format!("g{n:04}"))
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        let known_undo_entry = listed_copy(undo_paths, dst_undo, history.clone());
        journal.push(known_undo_entry.clone());

        let mv_before = ItemIdentity::inspect(&mv_src).unwrap();
        ensure_distinct_ctime(&dir_a, &mv_before);
        let mv_dst = moved_dir.join("mv0000");
        std::fs::rename(&mv_src, &mv_dst).unwrap();
        let mv_after = ItemIdentity::inspect(&mv_dst).unwrap();
        assert_ne!(mv_after, mv_before);
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![
                Step::MadeFile {
                    path: file_a.clone(),
                    identity: f0.clone(),
                },
                Step::Moved {
                    from: mv_src.clone(),
                    to: mv_dst.clone(),
                    before: mv_before,
                    after: mv_after.clone(),
                    rename_fat: false,
                },
            ],
        });

        let pending_redo_entry = listed_copy(redo_paths, dst_redo.clone(), history);
        let bad_list_path = list_path_of(&pending_redo_entry);
        journal.push(pending_redo_entry.clone());

        journal.undo().unwrap();
        ensure_distinct_ctime(&dir_a, &mv_after);
        journal.undo().unwrap();
        assert_eq!(journal.len(), 1);
        let mv_at_src = ItemIdentity::inspect(&mv_src).unwrap();
        assert_eq!(
            read_first_list_source(&known_undo_entry.steps[0]),
            mv_at_src
        );
        assert_eq!(read_first_list_source(&pending_redo_entry.steps[0]), f0);
        apply_persistent_fault(&bad_list_path, mode0400);

        ensure_distinct_ctime(&dir_a, &mv_at_src);
        let cancel = AtomicBool::new(false);
        let (tx, _rx) = channel();
        assert_eq!(journal.redo(1, &cancel, &tx).unwrap(), "newfile");

        assert!(file_a.exists());
        assert!(mv_dst.exists());
        let mv_redone = ItemIdentity::inspect(&mv_dst).unwrap();
        assert_ne!(mv_redone, mv_at_src);
        assert_eq!(
            journal.len(),
            2,
            "mode0400={mode0400}: landed undo entry must be preserved alongside prior undo entry"
        );
        assert_eq!(
            journal.redo_info().unwrap_err().msg,
            "there is nothing to redo",
            "mode0400={mode0400}: persistent capture exhaustion must clear unverified pending redos"
        );
        assert!(!dst_redo.join("f0000").exists());
        assert_eq!(
            read_first_list_source(&known_undo_entry.steps[0]),
            mv_redone,
            "mode0400={mode0400}: valid known undo list must still receive move-only update"
        );
        journal.undo().unwrap();
        assert!(!file_a.exists());
        assert!(mv_src.exists());
    }
}
