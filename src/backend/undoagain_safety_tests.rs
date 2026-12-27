use super::{both, entry, shift};
use crate::backend::copyfile::{test_before_remove, Unremoved};
use crate::backend::opsdispatch::{do_undo, Ops};
use crate::backend::renamecompat::{self, KEPT, STRANDED};
use crate::backend::undo::{copied, ItemIdentity, Journal, Step};
use crate::error::FleaError;
use flea::jsondoc::{self, Json};
use std::sync::{atomic::AtomicBool, mpsc};

fn refuse(journal: Journal) -> (Json, Journal) {
    let (tx, _rx) = mpsc::channel();
    let mut ops = Ops::new(tx);
    *ops.journal = journal;
    let mut reply = Vec::new();
    do_undo(&mut reply, &mut ops);
    let first = std::str::from_utf8(&reply).unwrap().lines().next().unwrap();
    let value = jsondoc::parse(first).unwrap();
    assert_eq!(value.get("t").and_then(Json::as_str), Some("error"), "{first}");
    (value, std::mem::replace(&mut *ops.journal, Journal::new()))
}

fn check_copy_refusal(kind: &str) {
    both(kind, |d, mut journal| {
        let old = d.file("old", "older");
        journal.push(entry("rename", vec![shift(&old, &d.join("renamed"))]));
        let original = d.dir("original");
        d.file("original/remnant", "small");
        d.file("original/data", "keep all data");
        let destination = d.join("moved");
        journal.push(entry("move", vec![shift(&original, &destination)]));
        let part = kind == KEPT;
        renamecompat::test_fail_renameat2(18);
        test_before_remove(move |source| {
            let error = FleaError {
                where_: "move".into(),
                path: source.to_string_lossy().into_owned(),
                msg: "fault at verified source removal".into(),
            };
            if part {
                std::fs::remove_file(source.join("data")).unwrap();
                Unremoved::Part(error)
            } else {
                Unremoved::Unsure(error)
            }
        });
        let (refusal, mut journal) = refuse(journal);
        assert_eq!(refusal.get("where").and_then(Json::as_str), Some(kind));
        assert_eq!(std::fs::read_to_string(original.join("data")).unwrap(), "keep all data");
        assert_eq!(destination.join("data").exists(), !part);
        assert!(destination.join("remnant").exists());
        assert_eq!(journal.undo().ok().as_deref(), Some("rename"), "{refusal:?}");
        assert!(old.exists());
        assert!(refusal.get("undo").is_none(), "{refusal:?}");
    });
}

#[test]
fn rename_kept_spends_the_undo_after_the_complete_copy_landed() {
    check_copy_refusal(KEPT);
}

#[test]
fn rename_stranded_spends_the_undo_when_source_removal_is_uncertain() {
    check_copy_refusal(STRANDED);
}

#[test]
fn a_staged_source_lost_at_removal_spends_the_entry() {
    both("late-source", |d, mut journal| {
        let old = super::history(d, &mut journal, 1);
        let _force = crate::backend::movebatch::ForceCopyGuard::hold();
        let aside = d.join("aside");
        test_before_remove(move |src| {
            std::fs::rename(src, &aside).unwrap();
            Unremoved::Part(crate::backend::copyfile::movable(src).unwrap_err())
        });
        let (reply, mut journal) = refuse(journal);
        assert_eq!(std::fs::read_to_string(d.join("from/f0")).unwrap(), "f0");
        assert!(!d.join("to/f0").exists());
        assert!(reply.get("undo").is_none(), "{reply:?}");
        assert_eq!(journal.undo().unwrap(), "rename");
        assert!(old.exists());
    });
}

#[test]
fn a_stuck_staging_sibling_spends_the_move() {
    use crate::backend::{copyfile, copystage, copystage_tests, movebatch};
    both("stuck-sibling", |d, mut journal| {
        let old = super::history(d, &mut journal, 1);
        let _force = movebatch::ForceCopyGuard::hold();
        let _seams = copystage_tests::sibling_only();
        copyfile::test_fail_write(Some((0, 28)));
        copystage::test_fail_discard(Some(5));
        let (reply, mut journal) = refuse(journal);
        copyfile::test_fail_write(None);
        assert_eq!(copystage_tests::parts(&d.join("from")).len(), 1);
        assert!(!d.join("from/f0").exists());
        assert_eq!(std::fs::read_to_string(d.join("to/f0")).unwrap(), "f0");
        assert!(reply.get("undo").is_none(), "{reply:?}");
        assert_eq!(journal.undo().unwrap(), "rename");
        assert!(old.exists());
    });
}

#[test]
fn a_staged_source_kept_whole_can_be_retried() {
    both("source-kept", |d, mut journal| {
        super::history(d, &mut journal, 1);
        let _force = crate::backend::movebatch::ForceCopyGuard::hold();
        test_before_remove(|src| Unremoved::Whole(FleaError {
            where_: "move".into(),
            path: src.to_string_lossy().into_owned(),
            msg: "could not remove the whole source".into(),
        }));
        let (reply, mut journal) = refuse(journal);
        assert_eq!(reply.get("undo").and_then(|undo| undo.get("retry")).and_then(Json::as_bool), Some(true));
        assert!(!d.join("from/f0").exists());
        assert_eq!(std::fs::read_to_string(d.join("to/f0")).unwrap(), "f0");
        assert_eq!(journal.undo().unwrap(), "move");
    });
}

#[test]
fn a_partly_removed_home_trash_source_spends_the_entry() {
    both("trash-remnant", |d, mut journal| {
        let old = d.file("old", "older");
        journal.push(entry("rename", vec![shift(&old, &d.join("renamed"))]));
        let original = d.dir("to/folder");
        d.file("to/folder/data", "whole file");
        d.file("to/folder/remnant", "other file");
        crate::backend::hometrash::set_test_trash_root(Some(d.join("Trash")));
        let mut trashed = crate::backend::hometrash::trash_to_home(&original, &AtomicBool::new(false)).unwrap();
        let stored = d.join("Trash/files").join(trashed.uri.strip_prefix("trash:///").unwrap());
        trashed.folder = Some(Box::new(ItemIdentity::inspect(original.parent().unwrap()).unwrap()));
        journal.push(entry("link", vec![Step::Trashed(trashed)]));

        renamecompat::test_fail_renameat2(18);
        test_before_remove(|src| {
            std::fs::remove_file(src.join("data")).unwrap();
            Unremoved::Part(FleaError {
                where_: "move".into(),
                path: src.to_string_lossy().into_owned(),
                msg: "the copy holds all of it".into(),
            })
        });
        let (reply, mut journal) = refuse(journal);
        crate::backend::hometrash::set_test_trash_root(None);
        assert_eq!(std::fs::read_to_string(original.join("data")).unwrap(), "whole file");
        assert!(stored.join("remnant").exists());
        assert!(!stored.join("data").exists());
        assert!(reply.get("undo").is_none(), "{reply:?}");
        assert_eq!(journal.undo().unwrap(), "rename");
        assert!(old.exists());
    });
}

#[test]
fn a_spent_copy_with_replace_still_reports_the_completed_restore() {
    both("spent-restores", |d, mut journal| {
        let trash_root = d.join("Trash");
        crate::backend::hometrash::set_test_trash_root(Some(trash_root));
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                crate::backend::hometrash::set_test_trash_root(None);
            }
        }
        let _reset = Reset;
        d.dir("from");
        d.dir("to");
        let mut steps = Vec::new();
        for name in ["first", "second"] {
            let source = d.file(&format!("from/{name}"), "copied");
            let destination = d.file(&format!("to/{name}"), "original");
            let old = crate::backend::hometrash::trash_to_home(&destination, &AtomicBool::new(false)).unwrap();
            std::fs::copy(&source, &destination).unwrap();
            steps.push(Step::Trashed(old));
            steps.push(copied(&source, &destination, ItemIdentity::inspect(&source).unwrap()).unwrap());
        }
        journal.push(entry("copy", steps));
        std::fs::write(d.join("to/first"), "edited after the copy").unwrap();
        let (refusal, mut journal) = refuse(journal);
        assert_eq!(std::fs::read_to_string(d.join("to/second")).unwrap(), "original");
        assert_eq!(std::fs::read_to_string(d.join("to/first")).unwrap(), "edited after the copy");
        assert_eq!(journal.undo().unwrap_err().msg, "there is nothing to undo");
        let progress = refusal.get("undo").expect("partial progress must be reported for a spent entry");
        assert_eq!(progress.get("retry").and_then(Json::as_bool), Some(false));
        assert_eq!(progress.get("completed").and_then(Json::as_f64), Some(1.0));
        assert_eq!(progress.get("total").and_then(Json::as_f64), Some(2.0));
    });
}

#[test]
fn concurrent_successful_undo_claims_each_publish_a_redo() {
    let d = crate::backend::testdir::TestDir::new("again-concurrent-redos");
    let (mut one, mut two) = (super::window(&d), super::window(&d));
    for name in ["first", "second"] {
        let original = d.file(name, name);
        one.push(entry("rename", vec![shift(&original, &d.join(&format!("{name}-renamed")))]));
    }
    let claimed_one = one.claim_undo_entry(None).unwrap();
    let claimed_two = two.claim_undo_entry(None).unwrap();
    one.reverse_claimed(claimed_one).unwrap();
    two.reverse_claimed(claimed_two).unwrap();
    let (tx, _rx) = mpsc::channel();
    let cancel = AtomicBool::new(false);
    assert_eq!(one.redo(1, &cancel, &tx).unwrap(), "rename");
    assert_eq!(two.redo(2, &cancel, &tx).unwrap(), "rename");
    assert!(d.join("first-renamed").exists() && d.join("second-renamed").exists());
    assert!(one.redo_info().is_err());
}
