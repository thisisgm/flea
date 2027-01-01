// Round 7 regression tests: move-only fstat length drift rejection and journal-only push/undo/put_back
// lock-freedom under undosharelock.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::Ran;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undoprobe;
use crate::backend::undoshare::{
    claim_redo, claim_undo_matching, finish_redone, finish_undone, on_before_finish_lock,
    push_entry_generation, put_back, PushResult, Shared, StoredRedo, JOURNAL_FILE,
};
use crate::jsondoc::render;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

fn dirty_journal(history: &Path) {
    let path = history.join(JOURNAL_FILE);
    let cur = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!(" {}", cur.trim_start())).unwrap();
}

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

fn wait_next_ctime_tick(dir: &Path, prev_c: (i64, i64)) {
    let probe = dir.join(".tick_r7_move");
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

// Move-only moved_except must revalidate fstat length on every known list via openat, rejecting any
// list extended by 1 byte before commit while patching an unchanged control list cleanly.
#[test]
fn r7_move_only_fstat_length_drift_rejects_modified_list_in_both_shared_modes() {
    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r7-move-fstat-drift");
        let history = root.join("history");
        let src = root.dir("src");
        let moved_dir = root.dir("moved");
        let dst_drift = root.dir("dst_drift");
        let dst_ctrl = root.dir("dst_ctrl");
        let orig = root.file("src/f0000", "payload");
        let moved = moved_dir.join("f0000");

        let mut journal = Journal::new();
        journal.attach_test_shared(history.clone());

        let mut batch = vec![orig.to_string_lossy().into_owned()];
        for n in 1..512 {
            batch.push(
                root.file(&format!("src/f{n:04}"), "x")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        let drift_entry = listed_copy(batch.clone(), dst_drift.clone(), history.clone());
        let drift_step = drift_entry.steps[0].clone();
        let drift_path = list_path_of(&drift_entry);
        let drift_orig_len = std::fs::metadata(&drift_path).unwrap().len();
        journal.push(drift_entry);

        let ctrl_entry = listed_copy(batch, dst_ctrl.clone(), history.clone());
        let ctrl_step = ctrl_entry.steps[0].clone();
        journal.push(ctrl_entry);

        let before = ItemIdentity::inspect(&orig).unwrap();
        std::fs::rename(&orig, &moved).unwrap();
        let after = ItemIdentity::inspect(&moved).unwrap();
        journal.push(Entry {
            op: "move".into(),
            steps: vec![Step::Moved {
                from: orig.clone(),
                to: moved.clone(),
                before: before.clone(),
                after: after.clone(),
                rename_fat: false,
            }],
        });

        // Undo the move so it sits in redo while both known copy lists stay on disk and in undo.
        journal.undo().unwrap();
        let before_redo_drift = read_first_list_source(&drift_step);
        let before_redo_ctrl = read_first_list_source(&ctrl_step);
        assert_eq!(before_redo_drift, before_redo_ctrl);
        wait_next_ctime_tick(&src, before_redo_ctrl.to_parts().5);

        let shared = Shared::at(history.clone()).unwrap();
        let (tx, _rx) = channel();
        let StoredRedo::Ok(replay) = claim_redo(&shared).unwrap().unwrap() else {
            panic!("expected move replay");
        };
        let Ran {
            mut entry,
            changes,
            recreated,
            hardlinks,
            result,
            mut records,
            ..
        } = replay.run(1, &AtomicBool::new(false), &tx);
        records.persist(Some(&history), &mut entry.steps);
        assert_eq!(result.unwrap(), "move");
        assert!(recreated.is_empty() && !changes.is_empty());
        let moved_now = ItemIdentity::inspect(&moved).unwrap();
        assert_ne!(moved_now, before_redo_ctrl);
        if fallback {
            dirty_journal(&history);
        }

        let drift_for_hook = drift_path.clone();
        let _hook = on_before_finish_lock(move |_dir, attempt| {
            if attempt == 0 {
                let mut f = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&drift_for_hook)
                    .unwrap();
                f.write_all(b"X").unwrap();
            }
        });

        undoprobe::reset();
        finish_redone(&shared, entry, &changes, &recreated, &hardlinks, false).unwrap();
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.locked_list_lstats, 0,
            "fallback={fallback}: zero list lstat under lock"
        );
        assert_eq!(counts.decodes, if fallback { 2 } else { 1 });

        // Restore original length on the drifted list so List::open can decode record 0 and prove
        // its slot was NOT rewritten by moved_except.
        assert_eq!(
            std::fs::metadata(&drift_path).unwrap().len(),
            drift_orig_len + 1
        );
        std::fs::OpenOptions::new()
            .write(true)
            .open(&drift_path)
            .unwrap()
            .set_len(drift_orig_len)
            .unwrap();
        assert_eq!(
            read_first_list_source(&drift_step),
            before_redo_drift,
            "fallback={fallback}: drifted list slot must NOT be modified"
        );
        assert_eq!(
            read_first_list_source(&ctrl_step),
            moved_now,
            "fallback={fallback}: unchanged control list slot must be patched cleanly"
        );
        let _ = src;
    }
}

// Journal-only rebasing in push_entry_generation, finish_undone, and put_back must NOT call
// rebase_list_step under undosharelock in either canonical parent-hit or leading-space fallback mode.
#[test]
fn r7_journal_only_push_undo_put_back_skip_list_rebase_under_lock() {
    let root = TestDir::new("undorebase-r7-journal-only");
    let history = root.join("history");
    let src = root.dir("src");
    let dir_d = root.dir("D");
    let dir_e = root.join("E");
    let mut journal = Journal::new();
    journal.attach_test_shared(history.clone());

    let mut paths = Vec::with_capacity(600);
    for n in 0..600 {
        paths.push(
            root.file(&format!("src/f{n:04}"), "v")
                .to_string_lossy()
                .into_owned(),
        );
    }
    let copy_entry = listed_copy(paths, dir_d.clone(), history.clone());
    journal.push(copy_entry);
    let f1 = root.file("keep1", "k1");
    let f2 = root.join("keep2");
    let b1 = ItemIdentity::inspect(&f1).unwrap();
    std::fs::rename(&f1, &f2).unwrap();
    let a1 = ItemIdentity::inspect(&f2).unwrap();
    let dummy_move = Entry {
        op: "move".into(),
        steps: vec![Step::Moved {
            from: f1,
            to: f2,
            before: b1,
            after: a1,
            rename_fat: false,
        }],
    };
    journal.undo().unwrap();

    // 1. Canonical push_entry_generation hitting parent = D in the pending copy list step.
    let db = ItemIdentity::inspect(&dir_d).unwrap();
    std::fs::rename(&dir_d, &dir_e).unwrap();
    let da = ItemIdentity::inspect(&dir_e).unwrap();
    let rename_d = Entry {
        op: "rename".into(),
        steps: vec![Step::Moved {
            from: dir_d.clone(),
            to: dir_e.clone(),
            before: db.clone(),
            after: da.clone(),
            rename_fat: false,
        }],
    };
    let shared = Shared::at(history.clone()).unwrap();
    let saved_with_redo = std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap();

    undoprobe::reset();
    let (res, _) = push_entry_generation(&shared, &rename_d).unwrap();
    assert!(matches!(res, PushResult::Stored));
    let c = undoprobe::snapshot();
    assert_eq!(
        c.locked_list_lstats, 0,
        "canonical push: zero locked list lstat"
    );
    assert_eq!(c.decodes, 1, "canonical push: single scan decode");

    // 2. Leading-space fallback push_entry_generation with pending copy list in redo.
    std::fs::write(
        history.join(JOURNAL_FILE),
        format!(" {}", saved_with_redo.trim_start()),
    )
    .unwrap();
    undoprobe::reset();
    let (res2, _) = push_entry_generation(&shared, &rename_d).unwrap();
    assert!(matches!(res2, PushResult::Stored));
    let c2 = undoprobe::snapshot();
    assert_eq!(
        c2.locked_list_lstats, 0,
        "fallback push: zero locked list lstat"
    );
    assert_eq!(c2.decodes, 2, "fallback push: scan + full-parse fallback");

    // 3. Leading-space fallback finish_undone with pending copy list in redo.
    let mut doc = decode(&saved_with_redo).unwrap();
    doc.undo.push(dummy_move);
    let base_doc_text = render(&encode(&doc));
    std::fs::write(history.join(JOURNAL_FILE), &base_doc_text).unwrap();
    let (_, order) = claim_undo_matching(&shared, None, true).unwrap().unwrap();
    dirty_journal(&history);
    undoprobe::reset();
    finish_undone(&shared, None, &[(db.clone(), da.clone())], order.generation).unwrap();
    let c3 = undoprobe::snapshot();
    assert_eq!(
        c3.locked_list_lstats, 0,
        "fallback finish_undone: zero locked list lstat"
    );
    assert_eq!(c3.decodes, 2);

    // 4. Leading-space fallback put_back with pending copy list in redo.
    std::fs::write(history.join(JOURNAL_FILE), &base_doc_text).unwrap();
    let (claimed, order2) = claim_undo_matching(&shared, None, true).unwrap().unwrap();
    dirty_journal(&history);
    undoprobe::reset();
    let kept = put_back(&shared, Some(&claimed), &[(db, da)], order2).unwrap();
    assert!(kept);
    let c4 = undoprobe::snapshot();
    assert_eq!(
        c4.locked_list_lstats, 0,
        "fallback put_back: zero locked list lstat"
    );
    assert_eq!(c4.decodes, 2);
    let _ = src;
}
