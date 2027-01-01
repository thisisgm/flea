// Regression and performance tests: third live hard-link ctime updates, evolving-view inner symlink
// discovery, copied directory symlink target preservation, linear O(M) flat moves, and zero-bloat overlays.
use crate::backend::collide::Policy;
use crate::backend::link::{self, LinkKind};
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::{Ran, Replay};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undoprobe;
use crate::backend::undorebase::{rebase_replay_step, CompactPath, DiskLinks, RebaseMap};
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
        "{mode:?}: finish_redone decode count"
    );
    result.unwrap()
}

// A third live hard-link name T sharing the same inode as S follows H's ctime update in both inline
// and 700-file listed copies across all 3 modes, while unrelated names, undo entries, and created slots stay isolated.
#[test]
fn r5_third_live_hardlink_follows_ctime_for_inline_and_listed_copy() {
    for mode in MODES {
        let root = TestDir::new("undorebase-r5-hl-third-inline");
        let history = root.join("history");
        let src_s = root.file("S", "third-hardlink-body");
        let src_t = root.join("T");
        std::fs::hard_link(&src_s, &src_t).unwrap();
        let link_h = root.join("H");
        let copy_c = root.join("C");
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        let (hid, _) = link::place(&LinkKind::Hard, &src_s, &link_h, None).unwrap();
        journal.push(Entry {
            op: "link".into(),
            steps: vec![Step::Linked {
                path: link_h.clone(),
                identity: hid,
                source: src_s.clone(),
                kind: LinkKind::Hard,
            }],
        });
        let t_id = ItemIdentity::inspect(&src_t).unwrap();
        std::fs::copy(&src_t, &copy_c).unwrap();
        let c_id = ItemIdentity::inspect(&copy_c).unwrap();
        journal.push(Entry {
            op: "copy".into(),
            steps: vec![copied_as(&src_t, &copy_c, t_id.clone(), c_id)],
        });

        journal.undo().unwrap();
        journal.undo().unwrap();
        wait_next_ctime_tick(root.path(), &ItemIdentity::inspect(&src_t).unwrap());

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "link",
            "third inline link {mode:?}"
        );
        assert_ne!(
            ItemIdentity::inspect(&src_t).unwrap().to_parts().5,
            t_id.to_parts().5,
            "distinct ctime tick"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "third inline copy {mode:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&copy_c).unwrap(),
            "third-hardlink-body"
        );
    }

    const COUNT: usize = 700;
    for mode in MODES {
        let root = TestDir::new("undorebase-r5-hl-third-listed");
        let history = root.join("history");
        root.dir("src");
        let dst = root.dir("dst");
        let src_s = root.file("S", "third-listed-body");
        let src_t = root.join("src/f0000");
        std::fs::hard_link(&src_s, &src_t).unwrap();
        let mut paths = vec![src_t.to_string_lossy().into_owned()];
        for n in 1..COUNT {
            paths.push(
                root.file(&format!("src/f{n:04}"), &format!("v{n}"))
                    .to_string_lossy()
                    .into(),
            );
        }
        let link_h = root.join("H");
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        let (hid, _) = link::place(&LinkKind::Hard, &src_s, &link_h, None).unwrap();
        journal.push(Entry {
            op: "link".into(),
            steps: vec![Step::Linked {
                path: link_h.clone(),
                identity: hid,
                source: src_s.clone(),
                kind: LinkKind::Hard,
            }],
        });
        let before_t = ItemIdentity::inspect(&src_t).unwrap();
        journal.push(listed_copy(paths, dst.clone(), history.clone()));

        journal.undo().unwrap();
        journal.undo().unwrap();
        wait_next_ctime_tick(root.path(), &ItemIdentity::inspect(&src_t).unwrap());

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "link",
            "third listed link {mode:?}"
        );
        assert_ne!(
            ItemIdentity::inspect(&src_t).unwrap().to_parts().5,
            before_t.to_parts().5,
            "distinct ctime tick"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "third listed copy {mode:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("f0000")).unwrap(),
            "third-listed-body"
        );
        assert_eq!(std::fs::read_to_string(dst.join("f0699")).unwrap(), "v699");
    }

    // Negative control: an unrelated path U holding a different inode (even if its recorded identity matches I0)
    // and an earlier undo entry with I0 must NEVER be rewritten by a hard-link transition on S/H.
    let root = TestDir::new("undorebase-r5-hl-neg");
    let src_s = root.file("S", "same");
    let unrelated_u = root.file("U", "different");
    let live_s = ItemIdentity::inspect(&src_s).unwrap();
    let mut old_s = live_s.clone();
    let (d, i, k, l, m, c, b) = old_s.to_parts();
    old_s = ItemIdentity::from_parts(d, i, k, l, m, (c.0.saturating_sub(5), c.1), b);
    let runtime = root.join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let undo_entry = Entry {
        op: "old".into(),
        steps: vec![Step::MadeFile {
            path: unrelated_u.clone(),
            identity: old_s.clone(),
        }],
    };
    let pending = Replay::from_steps(
        "copy".into(),
        vec![(
            copied_as(
                &unrelated_u,
                &root.join("out"),
                old_s.clone(),
                old_s.clone(),
            ),
            Some(old_s.clone()),
            None,
            None,
        )],
    );
    let doc = Doc {
        undo: vec![undo_entry.clone()],
        redo: vec![StoredRedo::Ok(pending)],
        push_gen: 1,
        job_gen: 1,
    };
    std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&doc))).unwrap();
    finish_redone(
        &shared,
        Entry {
            op: "noop".into(),
            steps: vec![],
        },
        &[],
        &[(
            CompactPath::from_path(&src_s),
            old_s.clone(),
            live_s.clone(),
        )],
        &[(old_s.clone(), live_s)],
        false,
    )
    .unwrap();
    let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
    assert_eq!(after.undo, vec![undo_entry], "undo entry stays untouched");
    let StoredRedo::Ok(r) = &after.redo[0] else {
        panic!()
    };
    assert_eq!(
        r.steps_data().1[0].1.as_ref(),
        Some(&old_s),
        "unrelated path U without live hard-link proof stays untouched"
    );
}

#[path = "undorebase_r5_b_tests.rs"]
mod b;
#[path = "undorebase_r5_c_tests.rs"]
mod c;
