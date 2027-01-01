// Regression tests for excluding skipped and unverified pending redo copy-list nonces
// before moved_except in local break-on-failure, shared staged/full parse failure,
// and shared capture exhaustion.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::decode;
use crate::backend::undoprobe;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{finish_redone, on_before_finish_lock, Shared, JOURNAL_FILE};
use std::fs::{File, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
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
        .find_map(|msg| match msg {
            OpMsg::TransferDone { entry, .. } => Some(entry),
            _ => None,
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

fn truncate_last_record_boundary(full: &[u8]) -> &[u8] {
    assert!(full.len() >= 16);
    let last_len = u64::from_le_bytes(full[full.len() - 8..].try_into().unwrap()) as usize;
    let cut = 16 + last_len;
    assert!(full.len() > cut);
    &full[..full.len() - cut]
}

fn ensure_distinct_ctime(dir: &Path, prev: &ItemIdentity) {
    let prev_c = prev.to_parts().5;
    let probe = dir.join(".tick_r11");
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

fn dirty_journal(history: &Path) {
    let path = history.join(JOURNAL_FILE);
    let cur = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!(" {}", cur.trim_start())).unwrap();
}

struct ListFixture {
    root: TestDir,
    history: PathBuf,
    dir_a: PathBuf,
    moved_dir: PathBuf,
    file_a: PathBuf,
    f0: ItemIdentity,
    _keep_ino: File,
    mv_src: PathBuf,
    mv_paths: Vec<String>,
    alias_paths: Vec<String>,
    journal: Journal,
}

impl ListFixture {
    fn push_list(&mut self, paths: Vec<String>, dst_name: &str) -> Entry {
        let entry = listed_copy(paths, self.root.dir(dst_name), self.history.clone());
        self.journal.push(entry.clone());
        entry
    }
}

fn make_fixture(tag: &str, shared: bool) -> ListFixture {
    let root = TestDir::new(tag);
    let history = root.join("history");
    let dir_a = root.dir("A");
    let moved_dir = root.dir("moved");
    let alias = root.join("alias");
    symlink(&dir_a, &alias).unwrap();

    let mut journal = Journal::new();
    if shared {
        journal.attach_test_shared(history.clone());
    }

    let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
    let keep_ino = File::open(&file_a).unwrap();
    let mv_src = root.file("A/mv0000", "mv");
    let mut mv_paths = vec![mv_src.to_string_lossy().into_owned()];
    let mut alias_paths = vec![alias.join("f0000").to_string_lossy().into_owned()];
    for n in 1..600 {
        let p = root.file(&format!("A/g{n:04}"), "y");
        mv_paths.push(p.to_string_lossy().into_owned());
        alias_paths.push(
            alias
                .join(format!("g{n:04}"))
                .to_string_lossy()
                .into_owned(),
        );
    }
    ListFixture {
        root,
        history,
        dir_a,
        moved_dir,
        file_a,
        f0,
        _keep_ino: keep_ino,
        mv_src,
        mv_paths,
        alias_paths,
        journal,
    }
}

fn move_and_recreate(f: &ListFixture) -> (ItemIdentity, ItemIdentity, ItemIdentity, Entry) {
    let mv_old = ItemIdentity::inspect(&f.mv_src).unwrap();
    ensure_distinct_ctime(&f.dir_a, &mv_old);
    let mv_dst = f.moved_dir.join("mv0000");
    std::fs::rename(&f.mv_src, &mv_dst).unwrap();
    let mv_new = ItemIdentity::inspect(&mv_dst).unwrap();
    assert_ne!(mv_new, mv_old);

    std::fs::remove_file(&f.file_a).unwrap();
    let (_, f1) = crate::backend::menu_actions::create_file(&f.dir_a, "f0000").unwrap();
    assert_ne!(f1, f.f0);
    let landed = Entry {
        op: "newfile".into(),
        steps: vec![Step::MadeFile {
            path: f.file_a.clone(),
            identity: f1.clone(),
        }],
    };
    (mv_old, mv_new, f1, landed)
}

// Local break-on-failure: when newer pending list A fails rebase_redo and breaks out of the loop,
// older skipped pending list B must be excluded from moved_except while valid undo-only list updates.
#[test]
fn r11_local_break_on_failure_skips_older_pending_list_in_moved_except() {
    let mut f = make_fixture("undorebase-r11-local-break", false);
    let known_undo = f.push_list(f.mv_paths.clone(), "dst_undo");

    let mv_before = ItemIdentity::inspect(&f.mv_src).unwrap();
    ensure_distinct_ctime(&f.dir_a, &mv_before);
    let mv_dst = f.moved_dir.join("mv0000");
    std::fs::rename(&f.mv_src, &mv_dst).unwrap();
    let mv_after = ItemIdentity::inspect(&mv_dst).unwrap();
    assert_ne!(mv_after, mv_before);
    f.journal.push(Entry {
        op: "recreate_and_move".into(),
        steps: vec![
            Step::MadeFile {
                path: f.file_a.clone(),
                identity: f.f0.clone(),
            },
            Step::Moved {
                from: f.mv_src.clone(),
                to: mv_dst.clone(),
                before: mv_before,
                after: mv_after.clone(),
                rename_fat: false,
            },
        ],
    });

    // Push pending_A first (visited first during redo) and pending_B second (older, skipped on break).
    let pending_a = f.push_list(f.alias_paths.clone(), "dst_a");
    let list_a_path = list_path_of(&pending_a);

    let mut list_b_paths = vec![mv_dst.to_string_lossy().into_owned()];
    list_b_paths.extend_from_slice(&f.mv_paths[1..]);
    let pending_b = f.push_list(list_b_paths, "dst_b");
    let list_b_probe_path = f.root.join("list_b_inode");
    std::fs::hard_link(list_path_of(&pending_b), &list_b_probe_path).unwrap();
    let mut pending_b_probe = pending_b.steps[0].clone();
    if let Step::Copied { from, .. } = &mut pending_b_probe {
        *from = list_b_probe_path;
    }

    f.journal.undo().unwrap();
    f.journal.undo().unwrap();
    ensure_distinct_ctime(&f.dir_a, &mv_after);
    f.journal.undo().unwrap();
    assert_eq!(f.journal.len(), 1);

    let mv_at_src = ItemIdentity::inspect(&f.mv_src).unwrap();
    assert_eq!(read_first_list_source(&known_undo.steps[0]), mv_at_src);
    assert_eq!(read_first_list_source(&pending_b.steps[0]), mv_at_src);
    assert_eq!(read_first_list_source(&pending_a.steps[0]), f.f0);

    // Let capture read list A (0) and list B (1), then chmod list A to 0400 before rebase_list_step (2).
    let list_a_hook = list_a_path.clone();
    undoprobe::reset();
    let _hook = undoprobe::on_list_lstat(move |prior| {
        if prior == 2 {
            std::fs::set_permissions(&list_a_hook, Permissions::from_mode(0o400)).unwrap();
        }
    });

    ensure_distinct_ctime(&f.dir_a, &mv_at_src);
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let redone = f.journal.redo(1, &cancel, &tx);
    drop(_hook);
    let _ = std::fs::set_permissions(&list_a_path, Permissions::from_mode(0o600));
    assert_eq!(redone.unwrap(), "recreate_and_move");

    let mv_redone = ItemIdentity::inspect(&mv_dst).unwrap();
    assert_ne!(mv_redone, mv_at_src);
    assert_eq!(f.journal.len(), 2);
    assert_eq!(
        f.journal.redo_info().unwrap_err().msg,
        "there is nothing to redo"
    );
    assert_eq!(read_first_list_source(&known_undo.steps[0]), mv_redone);
    assert_eq!(
        read_first_list_source(&pending_b_probe),
        mv_at_src,
        "skipped older pending redo list B must stay untouched by moved_except"
    );
}

// Shared staged-parse (fallback=false) and full-parse (fallback=true) break-on-failure:
// skipped older pending list B must be excluded from moved_except while valid undo-only list updates.
#[test]
fn r11_shared_break_on_failure_skips_older_pending_list_in_moved_except() {
    for fallback in [false, true] {
        let mut f = make_fixture("undorebase-r11-shared-break", true);
        let known_undo = f.push_list(f.mv_paths.clone(), "dst_undo");
        let pending_a = f.push_list(f.alias_paths.clone(), "dst_a");
        let list_a_path = list_path_of(&pending_a);
        let pending_b = f.push_list(f.mv_paths.clone(), "dst_b");

        // Undo B then A so redo stack is [B (older), A (newer, visited first)].
        f.journal.undo().unwrap();
        f.journal.undo().unwrap();
        if fallback {
            dirty_journal(&f.history);
        }

        let (mv_old, mv_new, f1, landed) = move_and_recreate(&f);
        let list_a_hook = list_a_path.clone();
        let _hook = on_before_finish_lock(move |_, attempt| {
            if attempt == 0 {
                std::fs::set_permissions(&list_a_hook, Permissions::from_mode(0o400)).unwrap();
            }
        });

        let shared = Shared::at(f.history.clone()).unwrap();
        let done = finish_redone(
            &shared,
            landed.clone(),
            &[(mv_old.clone(), mv_new.clone())],
            &[(CompactPath::from_path(&f.file_a), f.f0.clone(), f1)],
            &[],
            false,
        );
        drop(_hook);
        std::fs::set_permissions(&list_a_path, Permissions::from_mode(0o600)).unwrap();
        done.unwrap();

        let final_doc =
            decode(&std::fs::read_to_string(f.history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert_eq!(final_doc.undo.last(), Some(&landed));
        assert!(final_doc.redo.is_empty());
        assert_eq!(
            read_first_list_source(&known_undo.steps[0]),
            mv_new,
            "fallback={fallback}: valid undo-only list must receive move-only update"
        );
        assert_eq!(
            read_first_list_source(&pending_b.steps[0]),
            mv_old,
            "fallback={fallback}: skipped older pending redo list B must stay untouched"
        );
        assert_eq!(read_first_list_source(&pending_a.steps[0]), f.f0);
    }
}

// Shared capture exhaustion (both canonical and fallback): valid pending lists both newer and older
// than the failing manifest must stay untouched while the valid undo-only list still updates.
#[test]
fn r11_shared_capture_exhaustion_skips_unverified_pending_list_in_moved_except() {
    for fallback in [false, true] {
        let mut f = make_fixture("undorebase-r11-shared-exhaust", true);
        let known_undo = f.push_list(f.mv_paths.clone(), "dst_undo");
        let pending_newer = f.push_list(f.mv_paths.clone(), "dst_newer");
        let pending_bad = f.push_list(f.alias_paths.clone(), "dst_bad");
        let bad_path = list_path_of(&pending_bad);
        let pending_older = f.push_list(f.mv_paths.clone(), "dst_older");

        // Undo older, bad, newer so redo stack is [older, bad, newer (top)].
        f.journal.undo().unwrap();
        f.journal.undo().unwrap();
        f.journal.undo().unwrap();

        let full_bad = std::fs::read(&bad_path).unwrap();
        std::fs::write(&bad_path, truncate_last_record_boundary(&full_bad)).unwrap();
        if fallback {
            dirty_journal(&f.history);
        }

        let (mv_old, mv_new, f1, landed) = move_and_recreate(&f);
        let shared = Shared::at(f.history.clone()).unwrap();
        finish_redone(
            &shared,
            landed.clone(),
            &[(mv_old.clone(), mv_new.clone())],
            &[(CompactPath::from_path(&f.file_a), f.f0.clone(), f1)],
            &[],
            false,
        )
        .unwrap();

        let final_doc =
            decode(&std::fs::read_to_string(f.history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert_eq!(final_doc.undo.last(), Some(&landed));
        assert!(final_doc.redo.is_empty());
        assert_eq!(
            read_first_list_source(&known_undo.steps[0]),
            mv_new,
            "fallback={fallback}: valid undo-only list must receive move-only update"
        );
        assert_eq!(
            read_first_list_source(&pending_newer.steps[0]),
            mv_old,
            "fallback={fallback}: unverified newer pending list must stay untouched"
        );
        assert_eq!(
            read_first_list_source(&pending_older.steps[0]),
            mv_old,
            "fallback={fallback}: unverified older pending list must stay untouched"
        );
    }
}

#[path = "undorebase_r12_tests.rs"]
mod r12_tests;
