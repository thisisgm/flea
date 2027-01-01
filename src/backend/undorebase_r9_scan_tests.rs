// Round 9 scan-count regression tests: exact record-boundary truncation under a larger declared
// header count returns Incomplete, retries on unchanged journal JSON when restored, and clears
// unverified pending redos cleanly on persistent exhaustion while keeping landed undo and moves.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::trashmanifest::Manifest;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undoprobe;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{
    claim_redo, finish_redone, on_before_finish_lock, Doc, Shared, StoredRedo, JOURNAL_FILE,
};
use crate::jsondoc::render;
use std::fs::File;
use std::os::unix::fs::symlink;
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
        .find_map(|msg| {
            if let OpMsg::TransferDone { entry, .. } = msg {
                Some(entry)
            } else {
                None
            }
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

fn ensure_distinct_identity(dir: &Path, prev: &ItemIdentity) {
    let old_ino = prev.parts().1;
    let prev_c = prev.to_parts().5;
    for k in 0..16 {
        let p = dir.join(format!(".bump_r9s_{k}"));
        std::fs::write(&p, "z").unwrap();
        if ItemIdentity::inspect(&p).unwrap().parts().1 == old_ino {
            break;
        }
    }
    let probe = dir.join(".tick_r9s");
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

// Removes exactly one framed record (16 framing bytes + payload length) from the end of a manifest.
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

// Proves exact record-boundary truncation (599 complete frames under header count 600) is detected
// as Incomplete, retried on unchanged journal JSON when restored, and cleared cleanly when persistent.
#[test]
fn r9_exact_boundary_truncation_retry_and_exhaustion() {
    for fallback in [false, true] {
        // Part 1: Transient exact-boundary truncation restored at attempt 0 with unchanged JSON.
        let root = TestDir::new("undorebase-r9-boundary-retry");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dst = root.dir("dst");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        let mut journal = Journal::new();
        journal.attach_test_shared(history.clone());

        let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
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
        let copy_entry = listed_copy(paths, dst.clone(), history.clone());
        let list_path = list_path_of(&copy_entry);
        journal.push(copy_entry.clone());
        journal.undo().unwrap();

        if fallback {
            let jp = history.join(JOURNAL_FILE);
            let cur = std::fs::read_to_string(&jp).unwrap();
            std::fs::write(&jp, format!(" {}", cur.trim_start())).unwrap();
        }
        let journal_before = std::fs::read(history.join(JOURNAL_FILE)).unwrap();

        std::fs::remove_file(&file_a).unwrap();
        ensure_distinct_identity(&dir_a, &f0);
        let (_, f1) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        assert_ne!(f1, f0);

        let parked = root.join("parked_list");
        std::fs::rename(&list_path, &parked).unwrap();
        let full = std::fs::read(&parked).unwrap();
        std::fs::write(&list_path, truncate_last_record_boundary(&full)).unwrap();
        assert_eq!(count_raw_payload_frames(&list_path), 599);

        let list_for_hook = list_path.clone();
        let parked_for_hook = parked.clone();
        let expected_bytes = journal_before.clone();
        let _hook = on_before_finish_lock(move |dir, attempt| {
            if attempt == 0 {
                assert_eq!(
                    std::fs::read(dir.join(JOURNAL_FILE)).unwrap(),
                    expected_bytes
                );
                std::fs::rename(&parked_for_hook, &list_for_hook).unwrap();
            }
        });

        let shared = Shared::at(history.clone()).unwrap();
        let landed = Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: f1.clone(),
            }],
        };
        undoprobe::reset();
        finish_redone(
            &shared,
            landed,
            &[],
            &[(CompactPath::from_path(&file_a), f0.clone(), f1.clone())],
            &[],
            false,
        )
        .unwrap();
        drop(_hook);

        let counts = undoprobe::snapshot();
        assert_eq!(counts.locked_read_links, 0);
        assert_eq!(counts.locked_list_lstats, 0);
        assert_eq!(
            read_first_list_source(&copy_entry.steps[0]),
            f1,
            "fallback={fallback}: exact-boundary truncation must retry on unchanged JSON and update source to F1"
        );

        let (tx, _rx) = channel();
        let StoredRedo::Ok(replay) = claim_redo(&shared).unwrap().unwrap() else {
            panic!("expected rebased copy replay");
        };
        let ran = replay.run(1, &AtomicBool::new(false), &tx);
        assert_eq!(
            ran.result.unwrap(),
            "copy",
            "fallback={fallback}: subsequent redo must copy F1 cleanly"
        );
        assert!(dst.join("f0000").exists());

        // Part 2: Persistent exact-boundary truncation through retry exhaustion preserves landed
        // undo, clears unverified pending redos, and still applies moved_except to valid undo lists.
        let root = TestDir::new("undorebase-r9-boundary-exhaust");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dst_undo = root.dir("dst_undo");
        let dst_redo = root.dir("dst_redo");
        let moved_dir = root.dir("moved");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        let mut journal = Journal::new();
        journal.attach_test_shared(history.clone());

        let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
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
        let pending_redo_entry = listed_copy(redo_paths, dst_redo, history.clone());
        let bad_list_path = list_path_of(&pending_redo_entry);
        journal.push(pending_redo_entry);
        journal.undo().unwrap();

        let full_bad = std::fs::read(&bad_list_path).unwrap();
        std::fs::write(&bad_list_path, truncate_last_record_boundary(&full_bad)).unwrap();
        assert_eq!(count_raw_payload_frames(&bad_list_path), 599);

        let mv_old = ItemIdentity::inspect(&mv_src).unwrap();
        ensure_distinct_identity(&dir_a, &mv_old);
        let mv_dst = moved_dir.join("mv0000");
        std::fs::rename(&mv_src, &mv_dst).unwrap();
        let mv_new = ItemIdentity::inspect(&mv_dst).unwrap();
        assert_ne!(mv_new, mv_old);

        std::fs::remove_file(&file_a).unwrap();
        ensure_distinct_identity(&dir_a, &f0);
        let (_, f1) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();

        let doc = decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        let mut text = render(&encode(&Doc {
            undo: doc.undo,
            redo: doc.redo,
            push_gen: 1,
            job_gen: 1,
        }));
        if fallback {
            text = format!(" {}", text.trim_start());
        }
        std::fs::write(history.join(JOURNAL_FILE), &text).unwrap();

        let shared = Shared::at(history.clone()).unwrap();
        let landed = Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: f1.clone(),
            }],
        };
        finish_redone(
            &shared,
            landed.clone(),
            &[(mv_old, mv_new.clone())],
            &[(CompactPath::from_path(&file_a), f0, f1)],
            &[],
            false,
        )
        .unwrap();

        let final_doc =
            decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert!(
            final_doc.redo.is_empty(),
            "fallback={fallback}: persistent exact-boundary short file must clear unverified pending redos"
        );
        assert_eq!(
            final_doc.undo.last(),
            Some(&landed),
            "fallback={fallback}: persistent exact-boundary short file must preserve landed undo"
        );
        assert_eq!(
            read_first_list_source(&known_undo_entry.steps[0]),
            mv_new,
            "fallback={fallback}: valid known undo list must still receive moved_except update"
        );
    }
}
