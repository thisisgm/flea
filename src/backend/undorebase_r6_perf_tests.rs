// Memory, linear-visit, and lock-freedom gates for the unified component-edge trie and pre-opened list descriptors.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::{Ran, Replay};
use crate::backend::testdir::TestDir;
use crate::backend::trash::Entry as TrashEntry;
use crate::backend::undo::{Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::encode;
use crate::backend::undoprobe;
use crate::backend::undorebase::{CompactPath, DiskLinks, RebaseMap};
use crate::backend::undoshare::{
    claim_redo, finish_redone, on_before_finish_lock, Doc, Shared, StoredRedo, JOURNAL_FILE,
};
use crate::jsondoc::render;
use std::ffi::OsString;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

fn make_id(ino: u64, kind: u32) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        kind,
        16,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        None,
    )
}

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

// 5,000 symlinks under a 100-component shared destination directory (30-byte components) must share the
// 100 ancestor edges ONCE so retained path/component bytes stay well under 5 MB (never duplicating full paths at every level).
#[test]
fn r6_depth_100_5000_symlinks_share_ancestor_components_without_duplication() {
    const LINKS: usize = 5000;
    const DEPTH: usize = 100;
    let root = TestDir::new("undorebase-r6-depth100");
    let src = root.dir("src");
    let target = root.dir("target");
    let mut deep = PathBuf::from("/");
    for d in 0..DEPTH {
        deep.push(format!("component_{d:03}_0123456789abcdef"));
    }
    assert!(
        deep.as_os_str().len() > 3000,
        "destination path exceeds 3 KB across 100 components"
    );

    // Seed 5,000 symlinks in shallow src/, then copy all 5,000 into the 100-component destination via copy_link_in_list.
    let mut disk = DiskLinks::default();
    let mut names = Vec::with_capacity(LINKS);
    for i in 0..LINKS {
        let name = format!("link_{i:05}");
        let p = src.join(&name);
        symlink(&target, &p).unwrap();
        names.push(OsString::from(name));
    }
    disk.probe_dirs((0..LINKS).map(|i| src.join(format!("link_{i:05}"))));
    assert!(disk.has_links());

    let mut map = RebaseMap::split_with_links(
        std::iter::empty(),
        [(
            src.join("trigger").as_path(),
            &make_id(1, 0o100000),
            &make_id(2, 0o100000),
        )],
        disk,
    );
    for name in &names {
        map.copy_link_in_list(&src, &[], &deep, name);
    }

    assert_eq!(
        map.live_link_count(),
        LINKS * 2,
        "all 5,000 source and 5,000 deep destination symlinks are live"
    );
    assert_eq!(
        map.resolve_dir(&deep.join("link_04999")).as_ref(),
        target.as_path(),
        "deepest copied symlink resolves cleanly"
    );
    let retained = map.link_trie_retained_bytes();
    let target_bytes = LINKS * 2 * target.as_os_str().len();
    let byte_limit = 5 * 1024 * 1024 + target_bytes;
    assert!(
        retained < byte_limit,
        "5,000 symlinks at depth 100 retained {retained} bytes (limit {byte_limit}; shared ancestor edges prevent 1.59 GB duplication)"
    );
    let src_depth = src.components().count();
    let max_nodes = LINKS * 2 + DEPTH + src_depth + 20;
    assert!(
        map.link_trie_nodes() <= max_nodes,
        "trie nodes {} must share the {DEPTH} ancestor components once (limit {max_nodes})",
        map.link_trie_nodes()
    );
}

// 5,000 flat regular-file moves, 5,000 flat directory moves, and 5,000 distinct trashes must scale strictly
// linearly in O(M) across BOTH link and origin trie visits (with 0 and 1 unrelated symlink, plus a changed-slice retry).
#[test]
fn r6_flat_5000_file_dir_moves_and_trashes_scale_linearly_with_retry() {
    const OPS: usize = 5000;
    #[derive(Clone, Copy, Debug)]
    enum Workload {
        FileMoves,
        DirMoves,
        Trashes,
    }

    for workload in [Workload::FileMoves, Workload::DirMoves, Workload::Trashes] {
        for with_link in [false, true] {
            let root = TestDir::new("undorebase-r6-linear-5k");
            let work = root.dir("work");
            let out = root.dir("out");
            let other = root.dir("other");
            let alias = root.join("unrelated_alias");
            if with_link {
                symlink(&other, &alias).unwrap();
            }

            let mut steps = Vec::with_capacity(OPS + 1);
            for i in 0..OPS {
                match workload {
                    Workload::FileMoves => {
                        let b = make_id(10_000 + i as u64, 0o100000);
                        let a = make_id(20_000 + i as u64, 0o100000);
                        steps.push((
                            Step::Moved {
                                from: work.join(format!("f{i:05}")),
                                to: out.join(format!("f{i:05}")),
                                before: b.clone(),
                                after: a,
                                rename_fat: false,
                            },
                            Some(b),
                            None,
                            None,
                        ));
                    }
                    Workload::DirMoves => {
                        let b = make_id(30_000 + i as u64, 0o040000);
                        let a = make_id(40_000 + i as u64, 0o040000);
                        steps.push((
                            Step::Moved {
                                from: work.join(format!("d{i:05}")),
                                to: out.join(format!("d{i:05}")),
                                before: b.clone(),
                                after: a,
                                rename_fat: false,
                            },
                            Some(b),
                            None,
                            None,
                        ));
                    }
                    Workload::Trashes => {
                        let id = make_id(50_000 + i as u64, 0o100000);
                        steps.push((
                            Step::Trashed(TrashEntry {
                                original: work.join(format!("t{i:05}")),
                                uri: format!("trash:///t{i:05}"),
                                before: Vec::new(),
                                trashed_at: String::new(),
                                folder: None,
                            }),
                            Some(id),
                            None,
                            None,
                        ));
                    }
                }
            }
            if with_link {
                steps.push((
                    Step::MadeFile {
                        path: alias.join("touch"),
                        identity: make_id(99_999, 0o100000),
                    },
                    None,
                    Some((alias.clone(), make_id(99_998, 0o040000))),
                    None,
                ));
            }

            let recreated_path = match workload {
                Workload::FileMoves => work.join("f00000"),
                Workload::DirMoves => work.join("d00000"),
                Workload::Trashes => work.join("t00000"),
            };
            let (old_id, new_id) = match workload {
                Workload::FileMoves => (make_id(10_000, 0o100000), make_id(90_000, 0o100000)),
                Workload::DirMoves => (make_id(30_000, 0o040000), make_id(90_000, 0o040000)),
                Workload::Trashes => (make_id(50_000, 0o100000), make_id(90_000, 0o100000)),
            };

            // Local mode: exercises Capture::for_local_redo + locked walk.
            let mut journal = Journal::new();
            journal.test_push_redo(Replay::from_steps("batch-5k".into(), steps.clone()));
            undoprobe::reset();
            journal.test_rebase_redone(
                &[],
                &[(recreated_path.clone(), old_id.clone(), new_id.clone())],
            );
            let lc = undoprobe::snapshot();
            assert_eq!(
                lc.link_index_visits, 0,
                "local {workload:?} link={with_link}: zero link visits"
            );
            assert!(
                lc.origin_index_visits < 250_000,
                "local {workload:?} link={with_link}: origin visits {} must be linear O(M)",
                lc.origin_index_visits
            );
            assert_eq!(
                journal.test_redo_steps(0).unwrap()[0].1.as_ref(),
                Some(&new_id)
            );

            // Shared mode WITH a changed-slice retry (injecting an extra unprobed alias on attempt 0).
            let runtime = root.join("runtime");
            let shared = Shared::at(runtime.clone()).unwrap();
            let doc = Doc {
                undo: vec![],
                redo: vec![StoredRedo::Ok(Replay::from_steps(
                    "batch-5k".into(),
                    steps.clone(),
                ))],
                push_gen: 1,
                job_gen: 1,
            };
            std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&doc))).unwrap();

            let retry_alias = root.join("retry_alias");
            symlink(&other, &retry_alias).unwrap();
            let mut retry_steps = steps;
            retry_steps.push((
                Step::MadeFile {
                    path: retry_alias.join("probe"),
                    identity: make_id(99_991, 0o100000),
                },
                None,
                Some((retry_alias.clone(), make_id(99_992, 0o040000))),
                None,
            ));
            let retry_text = render(&encode(&Doc {
                undo: vec![],
                redo: vec![StoredRedo::Ok(Replay::from_steps(
                    "batch-5k-retry".into(),
                    retry_steps,
                ))],
                push_gen: 2,
                job_gen: 2,
            }));
            let _hook = on_before_finish_lock(move |dir, attempt| {
                if attempt == 0 {
                    std::fs::write(dir.join(JOURNAL_FILE), &retry_text).unwrap();
                }
            });

            undoprobe::reset();
            finish_redone(
                &shared,
                Entry {
                    op: "noop".into(),
                    steps: vec![],
                },
                &[],
                &[(CompactPath::from_path(&recreated_path), old_id, new_id)],
                &[],
                false,
            )
            .unwrap();
            let sc = undoprobe::snapshot();
            assert_eq!(
                sc.link_index_visits, 0,
                "shared+retry {workload:?} link={with_link}: zero link visits"
            );
            assert!(sc.origin_index_visits < 600_000, "shared+retry {workload:?} link={with_link}: origin visits {} must stay linear O(M)", sc.origin_index_visits);
            assert_eq!(sc.locked_read_links, 0);
            assert_eq!(sc.locked_disk_lstats, 0);
            assert_eq!(sc.locked_list_lstats, 0);
        }
    }
}

#[path = "undorebase_r6_perf_b_tests.rs"]
mod b;
