// Regression tests for rejected shared journals (Read::Newer and Read::Malformed)
// during finish_redone: propagate load_text errors before list::moved_except so
// unverified pending redo manifests remain byte-identical for both failed=true and failed=false.
use super::*;
use crate::backend::undostage::{read, Read};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
enum RejectKind {
    Newer,
    Malformed,
}

fn assert_rejected_journal_preserves_pending_list(tag: &str, kind: RejectKind, failed: bool) {
    let mut f = make_fixture(tag, true);
    let known_undo = f.push_list(f.mv_paths.clone(), "dst_undo");
    let pending_b = f.push_list(f.mv_paths.clone(), "dst_b");

    // Undo pending_b so known_undo is in undo and pending_b is pending in redo.
    f.journal.undo().unwrap();

    let undo_path = list_path_of(&known_undo);
    let before_undo = std::fs::read(&undo_path).unwrap();
    let list_b_path = list_path_of(&pending_b);
    let before_b = std::fs::read(&list_b_path).unwrap();

    let mv_old = ItemIdentity::inspect(&f.mv_src).unwrap();
    ensure_distinct_ctime(&f.dir_a, &mv_old);
    let mv_dst = f.moved_dir.join("mv0000");
    std::fs::rename(&f.mv_src, &mv_dst).unwrap();
    let mv_new = ItemIdentity::inspect(&mv_dst).unwrap();
    assert_ne!(mv_new, mv_old);

    let landed = Entry {
        op: "move".into(),
        steps: vec![Step::Moved {
            from: f.mv_src.clone(),
            to: mv_dst,
            before: mv_old.clone(),
            after: mv_new.clone(),
            rename_fat: false,
        }],
    };

    let journal_path = f.history.join(JOURNAL_FILE);
    let written = Arc::new(Mutex::new(None::<String>));
    let written_hook = Arc::clone(&written);
    let journal_hook = journal_path.clone();
    let _hook = on_before_finish_lock(move |_, attempt| {
        if attempt == 0 {
            let cur = std::fs::read_to_string(&journal_hook).unwrap();
            let mutated = match kind {
                RejectKind::Newer => {
                    let next = cur.replacen("\"v\": 3,", "\"v\": 999,", 1);
                    assert_ne!(next, cur, "expected canonical top-level version field");
                    assert!(matches!(read(&next), Read::Newer));
                    next
                }
                RejectKind::Malformed => {
                    let next = format!("{cur}}}");
                    assert!(matches!(read(&next), Read::Malformed));
                    next
                }
            };
            std::fs::write(&journal_hook, &mutated).unwrap();
            *written_hook.lock().unwrap() = Some(mutated);
        }
    });

    let shared = Shared::at(f.history.clone()).unwrap();
    let done = finish_redone(&shared, landed, &[(mv_old, mv_new)], &[], &[], failed);
    drop(_hook);

    assert!(
        done.is_err(),
        "{kind:?} failed={failed}: finish_redone must reject unreadable shared journal"
    );
    let expected_journal = written
        .lock()
        .unwrap()
        .clone()
        .expect("on_before_finish_lock must have run");
    assert_eq!(
        std::fs::read_to_string(&journal_path).unwrap(),
        expected_journal,
        "{kind:?} failed={failed}: rejected journal file must remain untouched"
    );
    assert_eq!(
        std::fs::read(&list_b_path).unwrap(),
        before_b,
        "{kind:?} failed={failed}: pending redo list B must stay byte-identical on rejected journal"
    );
    assert_eq!(
        std::fs::read(&undo_path).unwrap(),
        before_undo,
        "{kind:?} failed={failed}: unverified undo list must stay byte-identical on rejected journal"
    );
}

#[test]
fn r12_rejected_newer_journal_failed_true_preserves_pending_list() {
    assert_rejected_journal_preserves_pending_list(
        "undorebase-r12-newer-failed-true",
        RejectKind::Newer,
        true,
    );
}

#[test]
fn r12_rejected_newer_journal_failed_false_preserves_pending_list() {
    assert_rejected_journal_preserves_pending_list(
        "undorebase-r12-newer-failed-false",
        RejectKind::Newer,
        false,
    );
}

#[test]
fn r12_rejected_malformed_journal_failed_true_preserves_pending_list() {
    assert_rejected_journal_preserves_pending_list(
        "undorebase-r12-malformed-failed-true",
        RejectKind::Malformed,
        true,
    );
}

#[test]
fn r12_rejected_malformed_journal_failed_false_preserves_pending_list() {
    assert_rejected_journal_preserves_pending_list(
        "undorebase-r12-malformed-failed-false",
        RejectKind::Malformed,
        false,
    );
}
