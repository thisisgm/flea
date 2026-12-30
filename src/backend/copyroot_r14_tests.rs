use crate::backend::copyfile::{copy_any, move_cross_device, Progress};
use crate::backend::copymanifest::{finish_complete, test_room};
use crate::backend::copystage::{test_in_place, test_leaf_for};
use crate::backend::durable::Durability;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, Entry, ItemIdentity, Journal, Step};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn replace_without_records(moving: bool) {
    let d = TestDir::new("before-folder-settled");
    let source = d.dir("source");
    fs::write(source.join("one"), "one").unwrap();
    fs::write(source.join("two"), "two").unwrap();
    let dst = d.join("copy");
    let aside = d.join("aside");
    let replaced = d.join("replaced");
    let (root, marker) = (dst.clone(), replaced.clone());
    let cancel = AtomicBool::new(false);
    let mut sink = |_, _| {};
    let mut durability = Durability::begin(d.path());
    let mut p = Progress {
        cancel: &cancel, on_bytes: &mut sink, partial: None, tree: None, manifest: None,
        durability: Some(&mut durability), for_move: moving, copied_entries: 0,
    };
    test_room(Some(0));
    test_in_place(true);
    crate::backend::copyfile::landed::test_after_close(move || {
        // The next close belongs to the second file. The first already has its original creation identity.
        let first = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
        let leaf = first.file_name().unwrap().to_owned();
        crate::backend::copyfile::landed::test_after_close(move || {
            std::thread::sleep(Duration::from_millis(20));
            fs::rename(&first, &aside).unwrap();
            fs::write(&first, "theirs").unwrap();
            fs::write(&marker, leaf.as_encoded_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        });
    });
    let outcome = if moving { move_cross_device(&source, &dst, &mut p) } else { copy_any(&source, &dst, &mut p) };
    test_in_place(false);
    test_room(None);
    let name = fs::read_to_string(replaced).unwrap();
    if moving {
        assert_eq!(fs::read_to_string(source.join(&name)).ok().as_deref(), Some(name.as_str()), "{outcome:?}");
        assert!(outcome.unwrap_err().msg.contains("both kept"));
    } else {
        outcome.unwrap();
        let handle = finish_complete(p.manifest.take(), &dst, p.copied_entries);
        let mut step = copied_as(&source, &dst, ItemIdentity::inspect(&source).unwrap(), durability.landed.take().unwrap());
        if let Step::Copied { manifest, .. } = &mut step {
            *manifest = handle;
        }
        let mut journal = Journal::new();
        journal.push(Entry { op: "copy".into(), steps: vec![step] });
        assert!(journal.undo().is_err());
    }
    assert_eq!(fs::read_to_string(dst.join(name)).ok().as_deref(), Some("theirs"));
}

#[test]
fn a_count_cannot_undo_a_copy_with_a_same_count_replacement() {
    replace_without_records(false);
}

#[test]
fn a_count_cannot_remove_the_source_of_a_same_count_replacement() {
    replace_without_records(true);
}

#[test]
fn cancelling_an_in_place_copy_keeps_a_replacement_empty_root() {
    let d = TestDir::new("cancel-replaced-root");
    let source = d.dir("source");
    fs::write(source.join("file"), vec![7; 4 << 20]).unwrap();
    let dst = d.join("copy");
    let (at, aside) = (dst.clone(), d.join("aside"));
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let mut sink = move |_, _| {
        if !stop.swap(true, Ordering::Relaxed) {
            fs::rename(&at, &aside).unwrap();
            fs::create_dir(&at).unwrap();
        }
    };
    test_in_place(true);
    let _stream = crate::backend::copyfile::test_force_stream();
    let mut p = Progress {
        cancel: &cancel, on_bytes: &mut sink, partial: None, tree: None, manifest: None,
        durability: None, for_move: false, copied_entries: 0,
    };
    let outcome = copy_any(&source, &dst, &mut p);
    test_in_place(false);
    assert!(outcome.is_err());
    assert!(dst.is_dir());
    assert!(d.join("aside").is_dir());
}

#[test]
fn a_dead_named_file_stage_has_no_cleanup_ownership() {
    let d = TestDir::new("dead-file-stage");
    let mut process = std::process::Command::new("true").spawn().unwrap();
    let name = test_leaf_for(process.id(), 1);
    assert!(process.wait().unwrap().success());
    let replacement = d.file(&name, "theirs");
    crate::backend::copysweep::sweep(d.path(), &AtomicBool::new(false));
    assert_eq!(fs::read_to_string(replacement).ok().as_deref(), Some("theirs"));
}

#[test]
fn a_cancelled_folder_reports_its_private_path_after_a_refused_return() {
    let d = TestDir::new("cancel-kept-root");
    let source = d.dir("source");
    fs::write(source.join("file"), vec![7; 4 << 20]).unwrap();
    let dst = d.join("copy");
    let public = dst.clone();
    let cancel = AtomicBool::new(false);
    let mut sink = |_, _| {
        if !cancel.swap(true, Ordering::Relaxed) {
            fs::write(dst.join("foreign"), "keep inside").unwrap();
        }
    };
    fn occupy_root(at: &std::path::Path, public: std::path::PathBuf) {
        if at.file_name() == public.file_name() {
            fs::create_dir(&public).unwrap();
            fs::write(public.join("replacement"), "keep outside").unwrap();
        } else {
            crate::backend::undo::privatedir::faults::after_claim(move |at| occupy_root(at, public));
        }
    }
    crate::backend::undo::privatedir::faults::after_claim(move |at| occupy_root(at, public));
    let mut durability = Durability::begin(d.path());
    let _stream = crate::backend::copyfile::test_force_stream();
    test_in_place(true);
    let mut p = Progress {
        cancel: &cancel, on_bytes: &mut sink, partial: None, tree: None, manifest: None,
        durability: Some(&mut durability), for_move: false, copied_entries: 0,
    };
    let result = copy_any(&source, &dst, &mut p);
    test_in_place(false);
    let error = result.unwrap_err();
    let kept = p.partial.as_ref().unwrap();
    assert_ne!(kept, &dst, "{error:?}");
    assert_eq!(fs::read_to_string(kept.join("foreign")).unwrap(), "keep inside");
    assert_eq!(fs::read_to_string(dst.join("replacement")).unwrap(), "keep outside");
    assert!(error.msg.contains(&*kept.to_string_lossy()), "{error:?}");
    let identity = ItemIdentity::inspect(&source).unwrap();
    assert!(crate::backend::opsreq::transferitem::partial_step(&source, identity, &mut p, &mut error.clone()).is_none());
}
