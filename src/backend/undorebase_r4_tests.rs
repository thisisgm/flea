// Regression tests: hard-link source ctime tracking, stable parent aliases for inline and
// listed copies without following leaf symlinks, renamed parent symlinks, pending symlink overlay,
// and verified SharedFallback decode-counter execution during finish_redone.
use crate::backend::collide::Policy;
use crate::backend::link::{self, LinkKind};
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::{Ran, Replay, SavedSteps};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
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

type MoveList = Vec<(ItemIdentity, ItemIdentity)>;
type RecreateList = Vec<(PathBuf, ItemIdentity, ItemIdentity)>;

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
fn link_id(ino: u64) -> ItemIdentity {
    id(ino, 0o120000)
}

fn dirty_journal(history: &Path) {
    let path = history.join(JOURNAL_FILE);
    let cur = std::fs::read_to_string(&path).unwrap();
    // Leading space is valid JSON for jsondoc::parse but immediately fails undoscan's canonical fast-path check.
    std::fs::write(&path, format!(" {}", cur.trim_start())).unwrap();
}

fn wait_next_ctime_tick(root: &Path, prev: &ItemIdentity) {
    let probe = root.join(".ctime_tick_probe");
    let prev_c = prev.to_parts().5;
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
    let sandbox = TestDir::new("undorebase-r4-finishes");
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let doc = Doc {
        undo: vec![],
        redo: redo.into_iter().map(StoredRedo::Ok).collect(),
        push_gen: 1,
        job_gen: 1,
    };
    std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&doc))).unwrap();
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
            "{mode:?}: finish_redone decode count"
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
        "{mode:?}: finish_redone decode count"
    );
    result.unwrap()
}

// Redoing a hard link updates the source inode's ctime, so pending inline
// and 700-file listed copies reading the source path must follow the new ctime across all 3 modes.
#[test]
fn r4_hardlink_redo_tracks_source_ctime_for_inline_and_listed_copy() {
    for mode in MODES {
        // Inline copy of S after hard-linking S -> H.
        let root = TestDir::new("undorebase-r4-hl-inline");
        let history = root.join("history");
        let src = root.file("S", "hardlink-body");
        let link_path = root.join("H");
        let copy_path = root.join("C");
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        let (link_id, _) = link::place(&LinkKind::Hard, &src, &link_path, None).unwrap();
        journal.push(Entry {
            op: "link".into(),
            steps: vec![Step::Linked {
                path: link_path.clone(),
                identity: link_id,
                source: src.clone(),
                kind: LinkKind::Hard,
            }],
        });
        let src_id = ItemIdentity::inspect(&src).unwrap();
        std::fs::copy(&src, &copy_path).unwrap();
        let copy_id = ItemIdentity::inspect(&copy_path).unwrap();
        journal.push(Entry {
            op: "copy".into(),
            steps: vec![copied_as(&src, &copy_path, src_id.clone(), copy_id)],
        });

        journal.undo().unwrap();
        journal.undo().unwrap();
        wait_next_ctime_tick(root.path(), &ItemIdentity::inspect(&src).unwrap());

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "link",
            "inline link {mode:?}"
        );
        assert_ne!(
            ItemIdentity::inspect(&src).unwrap().to_parts().5,
            src_id.to_parts().5,
            "distinct ctime tick"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "inline copy {mode:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&copy_path).unwrap(),
            "hardlink-body"
        );
    }

    // 700-file listed copy containing S after hard-linking S -> H.
    const COUNT: usize = 700;
    for mode in MODES {
        let root = TestDir::new("undorebase-r4-hl-listed");
        let history = root.join("history");
        root.dir("src");
        let dst = root.dir("dst");
        let src_s = root.file("src/f0000", "hardlink-listed");
        let mut paths = vec![src_s.to_string_lossy().into_owned()];
        for n in 1..COUNT {
            paths.push(
                root.file(&format!("src/f{n:04}"), &format!("v{n}"))
                    .to_string_lossy()
                    .into(),
            );
        }
        let link_path = root.join("H");
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        let (link_id, _) = link::place(&LinkKind::Hard, &src_s, &link_path, None).unwrap();
        journal.push(Entry {
            op: "link".into(),
            steps: vec![Step::Linked {
                path: link_path.clone(),
                identity: link_id,
                source: src_s.clone(),
                kind: LinkKind::Hard,
            }],
        });
        let before_s = ItemIdentity::inspect(&src_s).unwrap();
        journal.push(listed_copy(paths, dst.clone(), history.clone()));

        journal.undo().unwrap();
        journal.undo().unwrap();
        wait_next_ctime_tick(root.path(), &ItemIdentity::inspect(&src_s).unwrap());

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "link",
            "listed link {mode:?}"
        );
        assert_ne!(
            ItemIdentity::inspect(&src_s).unwrap().to_parts().5,
            before_s.to_parts().5,
            "distinct ctime tick"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "listed copy {mode:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("f0000")).unwrap(),
            "hardlink-listed"
        );
        assert_eq!(std::fs::read_to_string(dst.join("f0699")).unwrap(), "v699");
    }

    // Negative control: redoing a SYMLINK must NOT emit a recreated entry for its source path.
    let root = TestDir::new("undorebase-r4-symlink-no-source");
    let src = root.file("S", "body");
    let sym_path = root.join("L");
    let (sym_id, _) = link::place(&LinkKind::Absolute, &src, &sym_path, None).unwrap();
    let entry = Entry {
        op: "link".into(),
        steps: vec![Step::Linked {
            path: sym_path.clone(),
            identity: sym_id,
            source: src.clone(),
            kind: LinkKind::Absolute,
        }],
    };
    let folder = ItemIdentity::inspect(root.path()).unwrap();
    std::fs::remove_file(&sym_path).unwrap();
    let replay = Replay::capture(entry, vec![Ok(folder)]).unwrap().unwrap();
    let (tx, _rx) = channel();
    let ran = replay.run(1, &AtomicBool::new(false), &tx);
    assert!(ran.result.is_ok());
    assert_eq!(
        ran.recreated.len(),
        1,
        "symlink redo must record only its link path, never its source"
    );
    assert_eq!(ran.recreated[0].0, CompactPath::from_path(&sym_path));
}

#[path = "undorebase_r4_b_tests.rs"]
mod b;
#[path = "undorebase_r4_c_tests.rs"]
mod c;
