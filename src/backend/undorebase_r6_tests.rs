// Functional regression tests for the unified component-edge trie overlay:
// vacated directory replacement (P -> R, Q -> P), trash-then-recreate of a probed symlink,
// and second-copied-directory cached disk symlink propagation.
use crate::backend::collide::Policy;
use crate::backend::link::LinkKind;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::{Ran, Replay};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undoprobe;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{claim_redo, finish_redone, Doc, Shared, StoredRedo, JOURNAL_FILE};
use crate::jsondoc::render;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

#[derive(Clone, Copy, Debug)]
enum Mode {
    Local,
    SharedFast,
    SharedFallback,
}

const MODES: [Mode; 3] = [Mode::Local, Mode::SharedFast, Mode::SharedFallback];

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

// Ensures recreating a file in `dir` produces a strictly distinct ItemIdentity (different inode or newer tick)
// so tests never flake under parallel ext4 inode reuse.
fn ensure_distinct_identity(dir: &Path, prev: &ItemIdentity) {
    let old_ino = prev.parts().1;
    let prev_c = prev.to_parts().5;
    let mut took_ino = false;
    for k in 0..16 {
        let p = dir.join(format!(".bump_ino_{k}"));
        std::fs::write(&p, "z").unwrap();
        if ItemIdentity::inspect(&p).unwrap().parts().1 == old_ino {
            took_ino = true;
            break;
        }
    }
    let probe = dir.join(".tick_probe");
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
    let _ = took_ino;
}

fn redo_with_mode(mode: Mode, history: &Path, journal: &mut Journal) -> String {
    let (tx, _rx) = channel();
    if matches!(mode, Mode::Local) {
        return journal.redo(1, &AtomicBool::new(false), &tx).unwrap();
    }
    let shared = Shared::at(history.to_path_buf()).unwrap();
    let StoredRedo::Ok(replay) = claim_redo(&shared).unwrap().unwrap() else {
        panic!("expected ok replay")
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
    records.persist(Some(history), &mut entry.steps);
    if matches!(mode, Mode::SharedFallback) {
        dirty_journal(history);
    }
    undoprobe::reset();
    finish_redone(
        &shared,
        entry,
        &changes,
        &recreated,
        &hardlinks,
        result.is_err(),
    )
    .unwrap();
    let counts = undoprobe::snapshot();
    assert_eq!(
        counts.locked_read_links, 0,
        "{mode:?}: zero read_link under lock"
    );
    assert_eq!(
        counts.locked_disk_lstats, 0,
        "{mode:?}: zero disk lstat under lock"
    );
    assert_eq!(
        counts.locked_list_lstats, 0,
        "{mode:?}: zero list lstat under lock"
    );
    assert_eq!(
        counts.decodes,
        if matches!(mode, Mode::SharedFallback) {
            2
        } else {
            1
        },
        "{mode:?}: exact decode count"
    );
    result.unwrap()
}

// Reads the first step's saved input (inline) or first list record's source identity (listed) of the oldest pending redo.
fn oldest_redo_first_input(
    mode: Mode,
    history: &Path,
    journal: &Journal,
    listed: bool,
) -> ItemIdentity {
    let (step, input) = if matches!(mode, Mode::Local) {
        let steps = journal.test_redo_steps(0).unwrap();
        (steps[0].0.clone(), steps[0].1.clone())
    } else {
        let doc = decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        let StoredRedo::Ok(replay) = &doc.redo[0] else {
            panic!("expected ok oldest redo")
        };
        let steps = replay.steps_data().1;
        (steps[0].0.clone(), steps[0].1.clone())
    };
    if listed {
        let mut reader = list::List::open(&step).unwrap();
        let Step::Copied { source, .. } = reader.next().unwrap().unwrap() else {
            panic!("expected copied list item")
        };
        source
    } else {
        input.expect("expected inline saved input")
    }
}

// Replacing a vacated directory name (P -> R, then Q -> P) must discover Q/inner -> A on demand
// without letting an old P/inner -> B mask hide it, both with and without an earlier probe of P/inner,
// for inline and listed final copies across all 3 modes.
#[test]
fn r6_vacated_dir_replacement_discovers_incoming_inner_symlink() {
    for with_step2 in [false, true] {
        for listed in [false, true] {
            for mode in MODES {
                let root = TestDir::new("undorebase-r6-vacated-dir");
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
                if !matches!(mode, Mode::Local) {
                    journal.attach_test_shared(history.clone());
                }

                // Step 1: Create A/f (F0).
                let (file_a, made_id) =
                    crate::backend::menu_actions::create_file(&dir_a, "f").unwrap();
                journal.push(Entry {
                    op: "newfile".into(),
                    steps: vec![Step::MadeFile {
                        path: file_a.clone(),
                        identity: made_id.clone(),
                    }],
                });

                // Optional Step 2: Copy P/inner/g -> out/g (probes P/inner -> B).
                if with_step2 {
                    let src_g = dir_p.join("inner/g");
                    let dst_g = out.join("g");
                    let sid = ItemIdentity::inspect(&src_g).unwrap();
                    std::fs::copy(&src_g, &dst_g).unwrap();
                    let cid = ItemIdentity::inspect(&dst_g).unwrap();
                    journal.push(Entry {
                        op: "copy-g".into(),
                        steps: vec![copied_as(&src_g, &dst_g, sid, cid)],
                    });
                }

                // Step 3: Rename P -> R.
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

                // Step 4: Rename Q -> P.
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

                // Step 5: Copy P/inner/f -> out/f (inline or 600-file listed).
                if listed {
                    let mut paths = vec![dir_p.join("inner/f").to_string_lossy().into_owned()];
                    for n in 1..600 {
                        root.file(&format!("A/x{n:04}"), "x");
                        paths.push(
                            dir_p
                                .join(format!("inner/x{n:04}"))
                                .to_string_lossy()
                                .into_owned(),
                        );
                    }
                    journal.push(listed_copy(paths, out.clone(), history.clone()));
                } else {
                    let src_f = dir_p.join("inner/f");
                    let dst_f = out.join("f");
                    let sid = ItemIdentity::inspect(&src_f).unwrap();
                    std::fs::copy(&src_f, &dst_f).unwrap();
                    let cid = ItemIdentity::inspect(&dst_f).unwrap();
                    journal.push(Entry {
                        op: "copy-f".into(),
                        steps: vec![copied_as(&src_f, &dst_f, sid, cid)],
                    });
                }

                let ops = if with_step2 { 5 } else { 4 };
                for _ in 0..ops {
                    journal.undo().unwrap();
                }
                ensure_distinct_identity(&dir_a, &made_id);

                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "newfile",
                    "s2={with_step2} list={listed} {mode:?}"
                );
                let new_f_id = ItemIdentity::inspect(&file_a).unwrap();
                assert_ne!(
                    new_f_id, made_id,
                    "recreated A/f must hold a distinct identity F1"
                );
                assert!(
                    !made_id.unchanged_for_move(&new_f_id),
                    "F0 must not match recreated F1 without rebasing"
                );

                // Verify saved input / list source slot was rebased to F1 immediately after Redo 1.
                let saved_in = oldest_redo_first_input(mode, &history, &journal, listed);
                assert_eq!(saved_in, new_f_id, "s2={with_step2} list={listed} {mode:?}: final copy input must be F1 right after create");

                if with_step2 {
                    assert_eq!(
                        redo_with_mode(mode, &history, &mut journal),
                        "copy-g",
                        "s2={with_step2} list={listed} {mode:?}"
                    );
                }
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "move-p",
                    "s2={with_step2} list={listed} {mode:?}"
                );
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "move-q",
                    "s2={with_step2} list={listed} {mode:?}"
                );
                let expected_copy_op = if listed { "copy" } else { "copy-f" };
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    expected_copy_op,
                    "s2={with_step2} list={listed} {mode:?}"
                );
                assert!(
                    out.join("f").exists(),
                    "s2={with_step2} list={listed} {mode:?}: out/f copied via Q/inner"
                );
            }
        }
    }
}

#[path = "undorebase_r6_b_tests.rs"]
mod b;
