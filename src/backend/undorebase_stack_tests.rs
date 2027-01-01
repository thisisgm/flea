// Separate-finish, move-stack, and parent/folder regression tests for local, fast-scan, and fallback redo rebasing.
use crate::backend::link::LinkKind;
use crate::backend::redo::{Replay, SavedSteps};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{finish_redone, Doc, Shared, StoredRedo, JOURNAL_FILE};
use crate::jsondoc::render;
use std::path::PathBuf;

fn id(ino: u64, kind: u32) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        kind,
        16,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        Some((1_700_000_000, 0)),
    )
}

fn reg(ino: u64) -> ItemIdentity {
    id(ino, 0o100000)
}

fn dir(ino: u64) -> ItemIdentity {
    id(ino, 0o040000)
}

fn link(ino: u64) -> ItemIdentity {
    id(ino, 0o120000)
}

#[derive(Clone, Copy, Debug)]
enum SharedMode {
    Fast,
    Fallback,
}

type MovedPairs = Vec<(ItemIdentity, ItemIdentity)>;
type RecreatedPairs = Vec<(PathBuf, ItemIdentity, ItemIdentity)>;

// Runs a sequence of separate redo finishes against one initial undo/redo stack in canonical fast or fallback mode.
fn run_shared(
    mode: SharedMode,
    undo: Vec<Entry>,
    redo: Vec<Replay>,
    finishes: &[(Entry, MovedPairs, RecreatedPairs)],
) -> (Vec<Entry>, Vec<SavedSteps>) {
    let sandbox = TestDir::new("undorebase-stack");
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let doc = Doc {
        undo,
        redo: redo.into_iter().map(StoredRedo::Ok).collect(),
        push_gen: 1,
        job_gen: 1,
    };
    let text = render(&encode(&doc));
    std::fs::write(runtime.join(JOURNAL_FILE), text).unwrap();
    for (pushed, changes, recreated) in finishes {
        if matches!(mode, SharedMode::Fallback) {
            // Prepend a leading space: valid JSON for jsondoc::parse, guaranteed to fail undoscan's canonical fast path.
            let cur = std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap();
            std::fs::write(runtime.join(JOURNAL_FILE), format!(" {}", cur.trim_start())).unwrap();
        }
        let compact: Vec<_> = recreated
            .iter()
            .map(|(p, o, n)| (CompactPath::from_path(p), o.clone(), n.clone()))
            .collect();
        crate::backend::undoprobe::reset();
        finish_redone(&shared, pushed.clone(), changes, &compact, &[], false).unwrap();
        let counts = crate::backend::undoprobe::snapshot();
        assert_eq!(
            counts.decodes,
            if matches!(mode, SharedMode::Fallback) {
                2
            } else {
                1
            },
            "{mode:?}: finish_redone decode pass count"
        );
    }
    let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
    let redo_steps = after
        .redo
        .into_iter()
        .map(|stored| match stored {
            StoredRedo::Ok(replay) => replay.steps_data().1,
            StoredRedo::Err(_) => panic!("expected ok replay"),
        })
        .collect();
    (after.undo, redo_steps)
}

fn run_local(
    undo: Vec<Entry>,
    redo: Vec<Replay>,
    finishes: &[(MovedPairs, RecreatedPairs)],
) -> Vec<SavedSteps> {
    let mut journal = Journal::new();
    for entry in undo {
        journal.push(entry);
    }
    let count = redo.len();
    for replay in redo {
        journal.test_push_redo(replay);
    }
    for (changes, recreated) in finishes {
        journal.test_rebase_redone(changes, recreated);
    }
    (0..count)
        .map(|i| journal.test_redo_steps(i).unwrap())
        .collect()
}

#[test]
fn separate_finishes_with_recycled_identity_leave_other_pending_redo_intact() {
    let (id40, id41, id42) = (link(40), link(41), link(42));
    let undo_entry = Entry {
        op: "link".into(),
        steps: vec![Step::Linked {
            path: PathBuf::from("/a/one"),
            identity: id41.clone(),
            source: PathBuf::from("/a/src"),
            kind: LinkKind::Absolute,
        }],
    };
    let make_redo = || {
        vec![Replay::from_steps(
            "copy".into(),
            vec![(
                Step::Copied {
                    from: PathBuf::from("/a/one"),
                    to: PathBuf::from("/a/copy"),
                    source: id40.clone(),
                    created: reg(99),
                    manifest: None,
                    manifest_nonce: None,
                    merge: false,
                    rename_fat: false,
                },
                Some(id40.clone()),
                None,
                None,
            )],
        )]
    };
    let pushed_one = Entry {
        op: "link".into(),
        steps: vec![Step::Linked {
            path: PathBuf::from("/a/one"),
            identity: id41.clone(),
            source: PathBuf::from("/a/src"),
            kind: LinkKind::Absolute,
        }],
    };
    let pushed_two = Entry {
        op: "link".into(),
        steps: vec![Step::Linked {
            path: PathBuf::from("/a/two"),
            identity: id42.clone(),
            source: PathBuf::from("/a/src"),
            kind: LinkKind::Absolute,
        }],
    };

    // Finish 1: redo /a/one (40 -> 41). Finish 2: redo /a/two (41 -> 42, exact recycled identity).
    let local_steps = run_local(
        vec![undo_entry.clone()],
        make_redo(),
        &[
            (
                vec![],
                vec![(PathBuf::from("/a/one"), id40.clone(), id41.clone())],
            ),
            (
                vec![],
                vec![(PathBuf::from("/a/two"), id41.clone(), id42.clone())],
            ),
        ],
    );
    assert_eq!(
        local_steps[0][0].1.as_ref(),
        Some(&id41),
        "local: /a/one copy stays at 41 after /a/two 41 -> 42"
    );
    let Step::Copied { source, .. } = &local_steps[0][0].0 else {
        panic!("expected copied")
    };
    assert_eq!(source, &id41, "local: /a/one copied source stays at 41");

    for mode in [SharedMode::Fast, SharedMode::Fallback] {
        let (after_undo, redo_steps) = run_shared(
            mode,
            vec![undo_entry.clone()],
            make_redo(),
            &[
                (
                    pushed_one.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/one"), id40.clone(), id41.clone())],
                ),
                (
                    pushed_two.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/two"), id41.clone(), id42.clone())],
                ),
            ],
        );
        assert_eq!(
            after_undo[0], undo_entry,
            "{mode:?}: earlier undo stayed untouched"
        );
        assert_eq!(
            after_undo[1], pushed_one,
            "{mode:?}: finish 1 undo stayed untouched by finish 2"
        );
        assert_eq!(
            redo_steps[0][0].1.as_ref(),
            Some(&id41),
            "{mode:?}: pending /a/one stays at 41"
        );
        let Step::Copied { source, .. } = &redo_steps[0][0].0 else {
            panic!("expected copied")
        };
        assert_eq!(
            source, &id41,
            "{mode:?}: pending /a/one copied source stays at 41"
        );
    }
}

#[test]
fn prior_move_landing_at_recycled_identity_is_not_corrupted_by_later_unrelated_recreate() {
    let (id40, id41, id42) = (reg(40), reg(41), reg(42));
    let make_redo = || {
        vec![Replay::from_steps(
            "copy".into(),
            vec![(
                Step::Copied {
                    from: PathBuf::from("/a/one"),
                    to: PathBuf::from("/a/copy"),
                    source: id40.clone(),
                    created: reg(99),
                    manifest: None,
                    manifest_nonce: None,
                    merge: false,
                    rename_fat: false,
                },
                Some(id40.clone()),
                None,
                None,
            )],
        )]
    };
    let empty_push = Entry {
        op: "noop".into(),
        steps: vec![],
    };

    let local = run_local(
        vec![],
        make_redo(),
        &[
            (vec![(id40.clone(), id41.clone())], vec![]),
            (
                vec![],
                vec![(PathBuf::from("/a/two"), id41.clone(), id42.clone())],
            ),
        ],
    );
    assert_eq!(
        local[0][0].1.as_ref(),
        Some(&id41),
        "local: move to 41 survives /a/two recreate 41 -> 42"
    );

    for mode in [SharedMode::Fast, SharedMode::Fallback] {
        let (_, redo) = run_shared(
            mode,
            vec![],
            make_redo(),
            &[
                (
                    empty_push.clone(),
                    vec![(id40.clone(), id41.clone())],
                    vec![],
                ),
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/two"), id41.clone(), id42.clone())],
                ),
            ],
        );
        assert_eq!(
            redo[0][0].1.as_ref(),
            Some(&id41),
            "{mode:?}: move to 41 survives /a/two recreate 41 -> 42"
        );
    }
}

#[path = "undorebase_stack_b_tests.rs"]
mod b;
