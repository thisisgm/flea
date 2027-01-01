// Regression tests: vacated/overwritten name expiry, listed copies at replay position,
// component-boundary ancestor directory moves, symlinked Step::Linked folders, and raw non-UTF-8 paths.
use crate::backend::collide::Policy;
use crate::backend::link::{self, LinkKind};
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::{Replay, SavedSteps};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{claim_redo, finish_redone, Doc, Shared, StoredRedo, JOURNAL_FILE};
use crate::jsondoc::render;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

fn id(ino: u64, kind: u32, ctime: i64) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        kind,
        16,
        (1_700_000_000, 0),
        (1_700_000_000 + ctime, 0),
        Some((1_700_000_000, 0)),
    )
}
fn reg(ino: u64) -> ItemIdentity {
    id(ino, 0o100000, 0)
}
fn reg_t(ino: u64, t: i64) -> ItemIdentity {
    id(ino, 0o100000, t)
}
fn dir(ino: u64) -> ItemIdentity {
    id(ino, 0o040000, 0)
}
fn link_id(ino: u64) -> ItemIdentity {
    id(ino, 0o120000, 0)
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Local,
    SharedFast,
    SharedFallback,
}

const MODES: [Mode; 3] = [Mode::Local, Mode::SharedFast, Mode::SharedFallback];

type MoveList = Vec<(ItemIdentity, ItemIdentity)>;
type RecreateList = Vec<(PathBuf, ItemIdentity, ItemIdentity)>;

fn dirty_journal(history: &Path) {
    let path = history.join(JOURNAL_FILE);
    let cur = std::fs::read_to_string(&path).unwrap();
    // Leading space is valid JSON for jsondoc::parse but immediately fails undoscan's canonical fast-path check.
    std::fs::write(&path, format!(" {}", cur.trim_start())).unwrap();
}

fn run_finishes(
    mode: Mode,
    redo: Vec<Replay>,
    finishes: &[(MoveList, RecreateList)],
) -> Vec<SavedSteps> {
    if matches!(mode, Mode::Local) {
        let mut journal = Journal::new();
        let count = redo.len();
        for replay in redo {
            journal.test_push_redo(replay);
        }
        for (changes, recreated) in finishes {
            journal.test_rebase_redone(changes, recreated);
        }
        return (0..count)
            .map(|i| journal.test_redo_steps(i).unwrap())
            .collect();
    }
    let sandbox = TestDir::new("undorebase-r3-finishes");
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let doc = Doc {
        undo: vec![],
        redo: redo.into_iter().map(StoredRedo::Ok).collect(),
        push_gen: 1,
        job_gen: 1,
    };
    let text = render(&encode(&doc));
    std::fs::write(runtime.join(JOURNAL_FILE), text).unwrap();
    let empty = Entry {
        op: "noop".into(),
        steps: vec![],
    };
    for (changes, recreated) in finishes {
        if matches!(mode, Mode::SharedFallback) {
            dirty_journal(&runtime);
        }
        let compact: Vec<_> = recreated
            .iter()
            .map(|(p, o, n)| (CompactPath::from_path(p), o.clone(), n.clone()))
            .collect();
        crate::backend::undoprobe::reset();
        finish_redone(&shared, empty.clone(), changes, &compact, &[], false).unwrap();
        let counts = crate::backend::undoprobe::snapshot();
        assert_eq!(
            counts.decodes,
            if matches!(mode, Mode::SharedFallback) {
                2
            } else {
                1
            },
            "{mode:?}: finish_redone decode pass count"
        );
    }
    let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
    after
        .redo
        .into_iter()
        .map(|s| match s {
            StoredRedo::Ok(r) => r.steps_data().1,
            StoredRedo::Err(_) => panic!(),
        })
        .collect()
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
    let crate::backend::redo::Ran {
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
            crate::backend::undo::list::unpark(&self.0);
        }
    }
    records.persist(Some(history), &mut entry.steps);
    let _unpark = UnparkGuard(crate::backend::undo::list::nonces(&entry.steps));
    if matches!(mode, Mode::SharedFallback) {
        dirty_journal(history);
    }
    crate::backend::undoprobe::reset();
    finish_redone(
        &shared,
        entry,
        &changes,
        &recreated,
        &hardlinks,
        result.is_err(),
    )
    .unwrap();
    let counts = crate::backend::undoprobe::snapshot();
    assert_eq!(
        counts.decodes,
        if matches!(mode, Mode::SharedFallback) {
            2
        } else {
            1
        },
        "{mode:?}: finish_redone decode pass count"
    );
    result.unwrap()
}

#[path = "undorebase_r3_a_tests.rs"]
mod a;
#[path = "undorebase_r3_b_tests.rs"]
mod b;
#[path = "undorebase_r3_c_tests.rs"]
mod c;
