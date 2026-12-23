//! The link worker when a source changes under it, and what it says about a link it had to leave somewhere.
use super::*;
use crate::backend::linkheld;
use crate::backend::opsdispatch::{run_link_held, test_reported_link, Ops};
use crate::backend::opsreq::LinkOutcome;
use crate::backend::renamecompat::{test_fail_hard_link, test_fail_renameat2, EOPNOTSUPP};
use crate::backend::undo::privatedir::faults;
use crate::jsondoc::Json;

const EIO: i32 = 5;
const ENOSPC: i32 = 28;

fn hard(shown: &Shown, sources: Vec<String>) -> LinkOutcome {
    let held = linkheld::capture(&sources).unwrap();
    let (path, policy) = (shown.path.clone(), Policy::default());
    run_link_held(
        "hard",
        sources,
        path,
        policy,
        Some(&held),
        Some(shown.selected()),
    )
}

// The held source passed both checks, and gives its name to another file just before the link is made of it.
#[test]
fn outline_link_never_lands_a_file_that_took_the_held_source_s_name() {
    let shown = shown("outline-link-source", false);
    let source = shown.root.file("one", "one");
    shown.root.assert_contains(&source);
    let (from, aside) = (source.clone(), shown.root.join("aside"));
    faults::after_mkdir(move |_| {
        std::fs::rename(&from, &aside).unwrap();
        std::fs::write(&from, "another").unwrap();
    });
    let done = hard(&shown, vec![text(&source)]);
    assert_eq!((done.ok, done.failed, done.steps), (0, 1, Vec::new()));
    assert!(
        done.first_err.contains("source changed"),
        "{}",
        done.first_err
    );
    assert_eq!(done.note, "");
    assert!(empty(&shown.path));
    assert_eq!(std::fs::read_to_string(source).unwrap(), "another");
}

// The link has its name when its folder is swapped, its source goes and it is edited: it is the only name left.
#[test]
fn outline_link_rollback_keeps_the_last_name_of_an_edited_file() {
    for replaced in [false, true] {
        let shown = shown("outline-link-last", false);
        let source = shown.root.file("one", "one");
        shown.root.assert_contains(&source);
        let (swap, left) = (shown.swap(), shown.moved().join("one"));
        let (from, edited) = (source.clone(), left.clone());
        test_hook::after_check(&shown.path.join("one"), 1, move || {
            swap();
            std::fs::remove_file(&from).unwrap();
            if replaced {
                std::fs::write(&from, "another").unwrap();
            }
            std::fs::write(&edited, "the only copy").unwrap();
        });
        let done = hard(&shown, vec![text(&source)]);
        shown.replacement_untouched("hard");
        assert_eq!((done.ok, done.failed, done.steps), (0, 1, Vec::new()));
        assert_eq!(std::fs::read_to_string(&left).unwrap(), "the only copy");
        let said = format!("its last name was left at {}", left.display());
        assert!(done.note.ends_with(&said), "{}", done.note);
    }
}

// The same before the link has its name: it cannot take it, and the source goes before the link is judged for its
// removal, or once it has been.
#[test]
fn outline_link_that_never_landed_is_kept_when_it_is_the_last_name() {
    for step in ["one.staged", "one"] {
        let shown = shown("outline-link-stage-last", false);
        let source = shown.root.file("one", "the only copy");
        shown.root.assert_contains(&source);
        let from = source.clone();
        test_hook::after_check(&shown.path.join(step), 1, move || {
            std::fs::remove_file(&from).unwrap();
        });
        test_fail_renameat2(EIO);
        let done = hard(&shown, vec![text(&source)]);
        assert_eq!((done.ok, done.failed), (0, 1), "{step}");
        let kept = done.note.split_once("link was kept as ");
        let (_, kept) = kept.unwrap_or_else(|| panic!("{step}: {}", done.note));
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "the only copy");
    }
}

// A mount without the rename flag gives the link its name through link(2). The source and that name both go before the
// private one is removed, so the private one stays and is named.
#[test]
fn outline_link_published_by_link_is_kept_when_every_other_name_goes() {
    let shown = shown("outline-link-public-last", false);
    let source = shown.root.file("one", "the only copy");
    let (from, public) = (source.clone(), shown.path.join("one"));
    shown.root.assert_contains(&source);
    shown.root.assert_contains(&public);
    test_hook::after_check(&shown.path.join("one.linked"), 1, move || {
        std::fs::remove_file(&from).unwrap();
        std::fs::remove_file(&public).unwrap();
    });
    test_fail_renameat2(EOPNOTSUPP);
    let done = hard(&shown, vec![text(&source)]);
    assert_eq!((done.ok, done.failed), (0, 1));
    let (why, kept) = done.note.split_once(" and was kept as ").unwrap();
    assert!(why.contains("may be the last one"), "{}", done.note);
    let kept = kept.split("; ").next().unwrap();
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "the only copy");
}

// The first source is missing, so its refusal is the first error; the second leaves its unfinished link behind.
#[test]
fn outline_link_that_stays_behind_is_named_whatever_failed_before_it() {
    for unread in [false, true] {
        for mixed in [false, true] {
            let shown = shown("outline-link-later", false);
            let mut sources = shown.sources();
            sources.truncate(1 + usize::from(mixed));
            sources.insert(0, text(&shown.root.join("missing")));
            if unread {
                faults::IDENTIFY.set(Some(EIO));
            } else {
                test_fail_renameat2(EOPNOTSUPP);
                test_fail_hard_link(Some(ENOSPC));
                faults::UNLINK.set(Some(EIO));
            }
            let (tx, _rx) = channel();
            let (mut ops, mut out) = (Ops::new(tx), Vec::new());
            let (dest, policy) = (shown.path.clone(), Policy::default());
            test_reported_link(&mut ops, &mut out, "absolute", sources, dest, policy);
            let line = String::from_utf8(out).unwrap();
            let doc = crate::jsondoc::parse(&line).unwrap();
            let said = |key| doc.get(key).and_then(Json::as_str).unwrap_or_default();
            let (kind, key) = if mixed {
                ("linked", "note")
            } else {
                ("error", "msg")
            };
            assert_eq!(said("t"), kind, "{line}");
            let (first, kept) = said(key).split_once("link was kept as ").expect(&line);
            assert!(
                first.contains("missing changed or no longer exists"),
                "{line}"
            );
            assert!(Path::new(kept).symlink_metadata().is_ok(), "{line}");
            assert_eq!(shown.path.join("two").symlink_metadata().is_ok(), mixed);
        }
    }
}
