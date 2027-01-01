// Regression tests for resolving symlinks before collapsing `..` across inline and listed
// copies in local, shared-fast, and shared-fallback redo modes.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::{Ran, Replay};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{claim_redo, finish_redone, Doc, Shared, StoredRedo, JOURNAL_FILE};
use crate::jsondoc::render;
use std::fs::File;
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
        .find_map(|msg| match msg {
            OpMsg::TransferDone { entry, .. } => Some(entry),
            _ => None,
        })
        .unwrap()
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
    struct UnparkGuard(Vec<u64>);
    impl Drop for UnparkGuard {
        fn drop(&mut self) {
            list::unpark(&self.0);
        }
    }
    records.persist(Some(history), &mut entry.steps);
    let _unpark = UnparkGuard(list::nonces(&entry.steps));
    if matches!(mode, Mode::SharedFallback) {
        dirty_journal(history);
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
    result.unwrap()
}

fn make_id(ino: u64) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        0o100000,
        16,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        Some((1_700_000_000, 0)),
    )
}

fn push_inline_copy(journal: &mut Journal, from: &Path, to: &Path, src_id: &ItemIdentity) {
    std::fs::copy(from, to).unwrap();
    let c0 = ItemIdentity::inspect(to).unwrap();
    journal.push(Entry {
        op: "copy".into(),
        steps: vec![copied_as(from, to, src_id.clone(), c0)],
    });
}

fn verify_recreate_and_copy(
    mode: Mode,
    history: &Path,
    journal: &mut Journal,
    file: &Path,
    f0: &ItemIdentity,
    dst_a: &Path,
    label: &str,
) {
    journal.undo().unwrap();
    journal.undo().unwrap();
    assert!(!file.exists() && !dst_a.exists());
    assert_eq!(
        redo_with_mode(mode, history, journal),
        "newfile",
        "{label} newfile {mode:?}"
    );
    assert_ne!(ItemIdentity::inspect(file).unwrap(), *f0);
    assert_eq!(
        redo_with_mode(mode, history, journal),
        "copy",
        "{label} copy {mode:?}"
    );
    assert!(dst_a.exists());
}

// Creating /r/A, copying /r/existing/../A (ordinary dir) via inline or listed copy (both base and
// explicit source paths), undoing both, and redoing both must match recreated /r/A across all modes.
#[test]
fn r11_parent_dir_dotdot_matches_recreated_inline_and_listed() {
    for mode in MODES {
        let root = TestDir::new("undorebase-r11-dotdot-inline");
        let history = root.join("history");
        root.dir("existing");
        let dst = root.dir("dst");
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }
        let (file_a, f0) = crate::backend::menu_actions::create_file(root.path(), "A").unwrap();
        let _keep_ino = File::open(&file_a).unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: f0.clone(),
            }],
        });
        let dotdot_a = root.path().join("existing").join("..").join("A");
        let dst_a = dst.join("A");
        push_inline_copy(&mut journal, &dotdot_a, &dst_a, &f0);
        verify_recreate_and_copy(mode, &history, &mut journal, &file_a, &f0, &dst_a, "inline");

        for explicit_source in [false, true] {
            let root = TestDir::new("undorebase-r11-dotdot-listed");
            let history = root.join("history");
            root.dir("existing");
            root.dir("other");
            let dst = root.dir("dst");
            let mut journal = Journal::new();
            if !matches!(mode, Mode::Local) {
                journal.attach_test_shared(history.clone());
            }
            let (file_a, f0) = crate::backend::menu_actions::create_file(root.path(), "A").unwrap();
            let _keep_ino = File::open(&file_a).unwrap();
            journal.push(Entry {
                op: "newfile".into(),
                steps: vec![Step::MadeFile {
                    path: file_a.clone(),
                    identity: f0.clone(),
                }],
            });
            let dotdot_a = root.path().join("existing").join("..").join("A");
            let mut paths = Vec::with_capacity(600);
            if explicit_source {
                for n in 0..599 {
                    paths.push(
                        root.file(&format!("other/f{n:04}"), "x")
                            .to_string_lossy()
                            .into(),
                    );
                }
                paths.push(dotdot_a.to_string_lossy().into_owned());
            } else {
                paths.push(dotdot_a.to_string_lossy().into_owned());
                for n in 1..600 {
                    root.file(&format!("f{n:04}"), "x");
                    paths.push(
                        root.path()
                            .join("existing")
                            .join("..")
                            .join(format!("f{n:04}"))
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
            journal.push(listed_copy(paths, dst.clone(), history.clone()));
            verify_recreate_and_copy(
                mode,
                &history,
                &mut journal,
                &file_a,
                &f0,
                &dst.join("A"),
                if explicit_source {
                    "listed-explicit"
                } else {
                    "listed-base"
                },
            );
        }
    }
}

// Symlink + `..` order preservation: link -> /r/sub/deep means /r/link/../A refers to /r/sub/A
// and NEVER /r/A, while /r/existing/../A still collapses to /r/A even when /r/link is live in the trie.
#[test]
fn r11_symlink_resolves_before_parent_dir_collapse() {
    for mode in MODES {
        for listed in [false, true] {
            let root = TestDir::new("undorebase-r11-sym-dotdot");
            let history = root.join("history");
            let sub = root.dir("sub");
            let deep = root.dir("sub/deep");
            let dst = root.dir("dst");
            let link = root.join("link");
            symlink(&deep, &link).unwrap();
            root.file("A", "decoy");

            let mut journal = Journal::new();
            if !matches!(mode, Mode::Local) {
                journal.attach_test_shared(history.clone());
            }
            let (sub_a, f0) = crate::backend::menu_actions::create_file(&sub, "A").unwrap();
            let _keep_ino = File::open(&sub_a).unwrap();
            journal.push(Entry {
                op: "newfile".into(),
                steps: vec![Step::MadeFile {
                    path: sub_a.clone(),
                    identity: f0.clone(),
                }],
            });
            let via_link = link.join("..").join("A");
            if listed {
                let mut paths = vec![via_link.to_string_lossy().into_owned()];
                for n in 1..600 {
                    root.file(&format!("sub/f{n:04}"), "x");
                    paths.push(
                        link.join("..")
                            .join(format!("f{n:04}"))
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
                journal.push(listed_copy(paths, dst.clone(), history.clone()));
            } else {
                push_inline_copy(&mut journal, &via_link, &dst.join("A"), &f0);
            }
            verify_recreate_and_copy(
                mode,
                &history,
                &mut journal,
                &sub_a,
                &f0,
                &dst.join("A"),
                if listed { "sym-listed" } else { "sym-inline" },
            );
        }

        // Negative control: recreating /r/A must NOT rewrite /r/link/../A (which targets /r/sub/A),
        // while /r/existing/../A MUST still rewrite to new_id even with /r/link live in the trie.
        let root = TestDir::new("undorebase-r11-sym-dotdot-neg");
        let deep = root.dir("sub/deep");
        root.dir("existing");
        let dst = root.dir("dst");
        let link = root.join("link");
        symlink(&deep, &link).unwrap();

        let (old_id, new_id) = (make_id(100), make_id(200));
        let via_link = link.join("..").join("A");
        let via_existing = root.path().join("existing").join("..").join("A");
        let replay = Replay::from_steps(
            "copy".into(),
            vec![
                (
                    copied_as(
                        &via_link,
                        &dst.join("from_link"),
                        old_id.clone(),
                        make_id(301),
                    ),
                    Some(old_id.clone()),
                    None,
                    None,
                ),
                (
                    copied_as(
                        &via_existing,
                        &dst.join("from_existing"),
                        old_id.clone(),
                        make_id(302),
                    ),
                    Some(old_id.clone()),
                    None,
                    None,
                ),
            ],
        );

        let steps = if matches!(mode, Mode::Local) {
            let mut journal = Journal::new();
            journal.test_push_redo(replay);
            journal.test_rebase_redone(&[], &[(root.join("A"), old_id.clone(), new_id.clone())]);
            journal.test_redo_steps(0).unwrap()
        } else {
            let runtime = root.join("runtime");
            let shared = Shared::at(runtime.clone()).unwrap();
            let doc = Doc {
                undo: vec![],
                redo: vec![StoredRedo::Ok(replay)],
                push_gen: 1,
                job_gen: 1,
            };
            std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&doc))).unwrap();
            if matches!(mode, Mode::SharedFallback) {
                dirty_journal(&runtime);
            }
            finish_redone(
                &shared,
                Entry {
                    op: "noop".into(),
                    steps: vec![],
                },
                &[],
                &[(
                    CompactPath::from_path(&root.join("A")),
                    old_id.clone(),
                    new_id.clone(),
                )],
                &[],
                false,
            )
            .unwrap();
            let after =
                decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
            let StoredRedo::Ok(r) = &after.redo[0] else {
                panic!("expected ok replay")
            };
            r.steps_data().1
        };

        assert_eq!(
            steps[0].1.as_ref(),
            Some(&old_id),
            "{mode:?}: /r/link/../A refers to /r/sub/A and must NOT falsely match recreated /r/A"
        );
        assert_eq!(
            steps[1].1.as_ref(),
            Some(&new_id),
            "{mode:?}: /r/existing/../A must still collapse to /r/A even when /r/link is live"
        );
    }
}

#[path = "undorebase_r13_tests.rs"]
mod r13_tests;

#[path = "undorebase_r14_tests.rs"]
mod r14_tests;
