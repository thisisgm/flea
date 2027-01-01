// Round 7 regression tests: concurrent known-list-to-redo retry & final-attempt exhaustion,
// plus standalone inline vacated-directory replacement with step 2 enabled.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::Ran;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undoprobe;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{
    claim_redo, finish_redone, on_before_finish_lock, Doc, Shared, StoredRedo, JOURNAL_FILE,
};
use crate::jsondoc::render;
use std::os::unix::fs::symlink;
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

fn ensure_distinct_identity(dir: &Path, prev: &ItemIdentity) {
    let old_ino = prev.parts().1;
    let prev_c = prev.to_parts().5;
    for k in 0..16 {
        let p = dir.join(format!(".bump_r7r_{k}"));
        std::fs::write(&p, "z").unwrap();
        if ItemIdentity::inspect(&p).unwrap().parts().1 == old_ino {
            break;
        }
    }
    let probe = dir.join(".tick_r7r");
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

fn read_first_list_source(step: &Step) -> ItemIdentity {
    let mut reader = list::List::open(step).unwrap();
    let Step::Copied { source, .. } = reader.next().unwrap().unwrap() else {
        panic!("expected copied list item");
    };
    source
}

// Known move-only list metadata must stay strictly separate from probed_lists so a known list
// concurrently added to redo triggers an unlocked retry (probing alias -> A and updating F0 -> F1),
// and final-attempt exhaustion clears unverified redos while preserving the landed undo entry.
#[test]
fn r7_concurrent_known_list_into_redo_retries_and_exhaustion_clears_unverified() {
    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r7-known-to-redo");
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
        journal.push(copy_entry.clone());
        journal.undo().unwrap();

        let doc_with_redo =
            decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert_eq!(doc_with_redo.redo.len(), 1);
        let injected_text = {
            let mut text = render(&encode(&doc_with_redo));
            if fallback {
                text = format!(" {}", text.trim_start());
            }
            text
        };

        std::fs::remove_file(&file_a).unwrap();
        ensure_distinct_identity(&dir_a, &f0);
        let (_, f1) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        assert_ne!(f1, f0);
        let mv_old = ItemIdentity::from_parts(9, 100, 0o100000, 1, (1, 0), (1, 0), None);
        let mv_new = ItemIdentity::from_parts(9, 100, 0o100000, 1, (1, 0), (2, 0), None);

        // Initial journal has the copy list in undo and EMPTY redo so L is known on disk but NOT probed.
        let init_doc = Doc {
            undo: vec![copy_entry.clone()],
            redo: vec![],
            push_gen: 1,
            job_gen: 1,
        };
        let mut init_text = render(&encode(&init_doc));
        if fallback {
            init_text = format!(" {}", init_text.trim_start());
        }
        std::fs::write(history.join(JOURNAL_FILE), &init_text).unwrap();

        let shared = Shared::at(history.clone()).unwrap();
        let inj_clone = injected_text.clone();
        let _hook = on_before_finish_lock(move |dir, attempt| {
            if attempt == 0 {
                std::fs::write(dir.join(JOURNAL_FILE), &inj_clone).unwrap();
            }
        });

        undoprobe::reset();
        let landed_entry = Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: f1.clone(),
            }],
        };
        finish_redone(
            &shared,
            landed_entry.clone(),
            &[(mv_old.clone(), mv_new.clone())],
            &[(CompactPath::from_path(&file_a), f0.clone(), f1.clone())],
            &[],
            false,
        )
        .unwrap();
        drop(_hook);
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.locked_read_links, 0,
            "fallback={fallback}: zero locked read_link"
        );
        assert_eq!(
            counts.locked_list_lstats, 0,
            "fallback={fallback}: zero locked list lstat"
        );
        assert!(
            counts.disk_read_links > 0,
            "fallback={fallback}: retry probed alias -> A"
        );

        assert_eq!(read_first_list_source(&copy_entry.steps[0]), f1);
        let (tx, _rx) = channel();
        let StoredRedo::Ok(replay) = claim_redo(&shared).unwrap().unwrap() else {
            panic!("expected rebased copy replay");
        };
        let ran = replay.run(1, &AtomicBool::new(false), &tx);
        assert_eq!(
            ran.result.unwrap(),
            "copy",
            "fallback={fallback}: redo copy must succeed with F1"
        );
        assert!(dst.join("f0000").exists());

        // Part 2: Final-attempt exhaustion with 3 distinct known lists injected on attempts 0, 1, 2.
        let mut docs_by_attempt = Vec::new();
        for k in 0..3 {
            let dst_k = root.dir(&format!("dst_exh_{k}"));
            let mut p = vec![alias.join("f0000").to_string_lossy().into_owned()];
            for n in 1..600 {
                p.push(
                    alias
                        .join(format!("f{n:04}"))
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            let e = listed_copy(p, dst_k, history.clone());
            journal.push(e);
            journal.undo().unwrap();
            let d = decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
            let mut t = render(&encode(&d));
            if fallback {
                t = format!(" {}", t.trim_start());
            }
            docs_by_attempt.push(t);
        }
        std::fs::write(history.join(JOURNAL_FILE), &init_text).unwrap();
        let _exh_hook = on_before_finish_lock(move |dir, attempt| {
            if let Some(t) = docs_by_attempt.get(attempt) {
                std::fs::write(dir.join(JOURNAL_FILE), t).unwrap();
            }
        });
        undoprobe::reset();
        finish_redone(
            &shared,
            landed_entry.clone(),
            &[(mv_old, mv_new)],
            &[(CompactPath::from_path(&file_a), f0, f1)],
            &[],
            false,
        )
        .unwrap();
        let ec = undoprobe::snapshot();
        assert_eq!(ec.locked_read_links, 0);
        assert_eq!(ec.locked_list_lstats, 0);
        let final_doc =
            decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert!(
            final_doc.redo.is_empty(),
            "fallback={fallback}: exhaustion must clear unverified redos"
        );
        assert_eq!(
            final_doc.undo.last(),
            Some(&landed_entry),
            "fallback={fallback}: exhaustion must preserve landed undo"
        );
    }
}

// Standalone inline vacated-directory replacement test with step 2 enabled (no listed copy or
// locked-list assertions), isolating the stale-mask defect on R5 independently.
#[test]
fn r7_standalone_inline_vacated_dir_replacement_with_step2() {
    for mode in [0u8, 1, 2] {
        let root = TestDir::new("undorebase-r7-inline-vacated");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dir_b = root.dir("B");
        let dir_p = root.dir("P");
        let dir_q = root.dir("Q");
        let dir_r = root.join("R");
        let out = root.dir("out");
        symlink(&dir_b, dir_p.join("inner")).unwrap();
        symlink(&dir_a, dir_q.join("inner")).unwrap();
        let _bg = root.file("B/g", "payload-g");
        let mut journal = Journal::new();
        if mode != 0 {
            journal.attach_test_shared(history.clone());
        }

        let (file_a, made_id) = crate::backend::menu_actions::create_file(&dir_a, "f").unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: made_id.clone(),
            }],
        });

        let (src_g, dst_g) = (dir_p.join("inner/g"), out.join("g"));
        let gsid = ItemIdentity::inspect(&src_g).unwrap();
        std::fs::copy(&src_g, &dst_g).unwrap();
        let gcid = ItemIdentity::inspect(&dst_g).unwrap();
        journal.push(Entry {
            op: "copy-g".into(),
            steps: vec![copied_as(&src_g, &dst_g, gsid, gcid)],
        });

        let pb = ItemIdentity::inspect(&dir_p).unwrap();
        std::fs::rename(&dir_p, &dir_r).unwrap();
        let pa = ItemIdentity::inspect(&dir_r).unwrap();
        journal.push(Entry {
            op: "move-p".into(),
            steps: vec![Step::Moved {
                from: dir_p.clone(),
                to: dir_r.clone(),
                before: pb,
                after: pa,
                rename_fat: false,
            }],
        });

        let qb = ItemIdentity::inspect(&dir_q).unwrap();
        std::fs::rename(&dir_q, &dir_p).unwrap();
        let qa = ItemIdentity::inspect(&dir_p).unwrap();
        journal.push(Entry {
            op: "move-q".into(),
            steps: vec![Step::Moved {
                from: dir_q.clone(),
                to: dir_p.clone(),
                before: qb,
                after: qa,
                rename_fat: false,
            }],
        });

        let (src_f, dst_f) = (dir_p.join("inner/f"), out.join("f"));
        let fsid = ItemIdentity::inspect(&src_f).unwrap();
        std::fs::copy(&src_f, &dst_f).unwrap();
        let fcid = ItemIdentity::inspect(&dst_f).unwrap();
        journal.push(Entry {
            op: "copy-f".into(),
            steps: vec![copied_as(&src_f, &dst_f, fsid, fcid)],
        });

        for _ in 0..5 {
            journal.undo().unwrap();
        }
        ensure_distinct_identity(&dir_a, &made_id);

        let (tx, _rx) = channel();
        if mode == 0 {
            assert_eq!(
                journal.redo(1, &AtomicBool::new(false), &tx).unwrap(),
                "newfile"
            );
        } else {
            let shared = Shared::at(history.clone()).unwrap();
            let StoredRedo::Ok(replay) = claim_redo(&shared).unwrap().unwrap() else {
                panic!("expected newfile replay");
            };
            let Ran {
                entry,
                changes,
                recreated,
                hardlinks,
                result,
                ..
            } = replay.run(1, &AtomicBool::new(false), &tx);
            if mode == 2 {
                dirty_journal(&history);
            }
            finish_redone(
                &shared,
                entry,
                &changes,
                &recreated,
                &hardlinks,
                result.is_err(),
            )
            .unwrap();
            assert_eq!(result.unwrap(), "newfile");
        }
        let new_f_id = ItemIdentity::inspect(&file_a).unwrap();
        assert_ne!(new_f_id, made_id);
        let saved_in = if mode == 0 {
            journal.test_redo_steps(0).unwrap()[0].1.clone().unwrap()
        } else {
            let doc =
                decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
            let StoredRedo::Ok(r) = &doc.redo[0] else {
                panic!("expected copy-f replay");
            };
            r.steps_data().1[0].1.clone().unwrap()
        };
        assert_eq!(
            saved_in, new_f_id,
            "mode={mode}: inline step 5 input must rebase to F1"
        );
    }
}
