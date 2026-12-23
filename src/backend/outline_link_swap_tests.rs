//! The link worker against a folder swapped under it: relative, absolute and hard links, and a Replace.
use super::*;
use crate::backend::linkheld;
use crate::backend::renamecompat::{test_fail_hard_link, test_fail_renameat2, EOPNOTSUPP};
use crate::backend::undo::privatedir::faults;
use std::sync::mpsc::Receiver;

const WAIT: Duration = Duration::from_secs(30);

fn linked(rx: &Receiver<OpMsg>) -> (usize, usize, Vec<Step>, String) {
    match rx.recv_timeout(WAIT).unwrap() {
        OpMsg::Linked {
            ok,
            failed,
            entry,
            first_err,
            ..
        } => (ok, failed, entry.steps, first_err),
        _ => panic!("a link request answers Linked"),
    }
}

#[test]
fn outline_link_worker_refuses_a_folder_swapped_after_acceptance() {
    for link in [false, true] {
        for op in ["relative", "absolute", "hard"] {
            let shown = shown("outline-link-accepted", link);
            let (release, entered) = opsdispatch::test_hold_link(&shown.path);
            let (tx, rx) = channel();
            let (mut ops, mut out) = (opsdispatch::Ops::new(tx), Vec::new());
            let dest = text(&shown.path);
            let into = (dest.as_str(), Some(shown.held));
            linkheld::start(
                &mut out,
                &mut ops,
                None,
                op,
                shown.sources(),
                into,
                Ask::default(),
            );
            assert!(
                out.is_empty(),
                "{op} is accepted: {}",
                String::from_utf8_lossy(&out)
            );
            entered.recv_timeout(WAIT).unwrap();
            shown.swap()();
            drop(release);
            let (ok, failed, steps, error) = linked(&rx);
            shown.replacement_untouched(op);
            assert!(
                empty(&shown.moved()),
                "{op} linked into the folder that left"
            );
            assert_eq!((ok, failed, steps), (0, 2, Vec::new()), "{op}");
            assert_eq!(error, DEST_REPLACED, "{op}");
        }
    }
}

#[test]
fn outline_link_worker_refuses_a_folder_swapped_between_two_sources() {
    for link in [false, true] {
        for op in ["relative", "absolute", "hard"] {
            // The swap lands while the first link is made, so that link is taken back and the second never starts.
            let during = shown("outline-link-during", link);
            test_hook::after_check(&during.path, 1, during.swap());
            let done = opsdispatch::run_link_held(
                op,
                during.sources(),
                during.path.clone(),
                Policy::default(),
                None,
                Some(during.selected()),
            );
            during.replacement_untouched(op);
            assert!(empty(&during.moved()), "{op} left a link behind");
            assert_eq!(
                (done.ok, done.failed, done.steps),
                (0, 2, Vec::new()),
                "{op}"
            );
            assert!(
                done.first_err.ends_with(DEST_REPLACED),
                "{op}: {}",
                done.first_err
            );
            // The swap lands once the first link is whole, so only that one stands and only it is journaled.
            let between = shown("outline-link-between", link);
            test_hook::after_check(&between.path, 2, between.swap());
            let done = opsdispatch::run_link_held(
                op,
                between.sources(),
                between.path.clone(),
                Policy::default(),
                None,
                Some(between.selected()),
            );
            between.replacement_untouched(op);
            assert_eq!(names(&between.moved()), ["one"], "{op}");
            assert_eq!((done.ok, done.failed, done.steps.len()), (1, 1, 1), "{op}");
            assert_eq!(done.first_err, DEST_REPLACED, "{op}");
        }
    }
}

#[test]
fn outline_link_worker_lands_and_undoes_a_link_in_the_folder_that_was_shown() {
    for op in ["relative", "absolute", "hard"] {
        let shown = shown("outline-link-stands", false);
        let sources = shown.sources();
        let done = opsdispatch::run_link_held(
            op,
            sources.clone(),
            shown.path.clone(),
            Policy::default(),
            None,
            Some(shown.selected()),
        );
        assert_eq!((done.ok, done.failed), (2, 0), "{op}: {}", done.first_err);
        assert_eq!(
            std::fs::read_to_string(shown.path.join("one")).unwrap(),
            "one",
            "{op}"
        );
        if op == "relative" {
            assert_eq!(
                std::fs::read_link(shown.path.join("one")).unwrap(),
                Path::new("../one")
            );
        }
        assert!(
            matches!(&done.steps[0], Step::Linked { path, .. } if *path == shown.path.join("one"))
        );
        let mut journal = Journal::new();
        journal.push(crate::backend::undo::Entry {
            op: "link".into(),
            steps: done.steps,
        });
        journal.undo().unwrap();
        assert!(empty(&shown.path), "{op}");
    }
}

#[test]
fn outline_link_replace_never_trashes_from_the_folder_that_took_the_name() {
    let shown = shown("outline-link-replace", false);
    let _trash = trash_root(&shown.root);
    let source = text(&shown.root.file(MINE, "incoming"));
    shown.root.file(&format!("A/{MINE}"), "old");
    let policy = shown.replacing(std::slice::from_ref(&source));
    test_hook::after_check(&shown.path, 1, shown.swap());
    let done = opsdispatch::run_link_held(
        "absolute",
        vec![source],
        shown.path.clone(),
        policy,
        None,
        Some(shown.selected()),
    );
    shown.replacement_untouched("replace");
    assert_eq!((done.ok, done.failed, done.steps), (0, 1, Vec::new()));
    assert_eq!(
        std::fs::read_to_string(shown.moved().join(MINE)).unwrap(),
        "old",
        "the old item is back"
    );
}

// A becomes B while a link is taken back, and B/one is given to someone else's file before or after the claim's own check.
#[test]
fn outline_link_rollback_keeps_a_file_that_took_the_link_s_name() {
    for op in ["relative", "absolute", "hard"] {
        // The steps at the leaf: it has its name, its identity is read, and the moment before it is claimed.
        for step in [1, 2, 3] {
            let shown = shown("outline-link-rollback", false);
            let leaf = shown.path.join("one");
            let swap = shown.swap();
            let taken = shown.moved().join("one");
            let steal = move |taken: PathBuf| {
                std::fs::remove_file(&taken).unwrap();
                std::fs::write(&taken, "sentinel").unwrap();
            };
            if step == 1 {
                test_hook::after_check(&leaf, 1, move || {
                    swap();
                    steal(taken);
                });
            } else {
                test_hook::after_check(&leaf, 1, swap);
                test_hook::after_check(&leaf, step - 1, move || steal(taken));
            }
            let done = opsdispatch::run_link_held(
                op,
                shown.sources(),
                shown.path.clone(),
                Policy::default(),
                None,
                Some(shown.selected()),
            );
            shown.replacement_untouched(op);
            assert_eq!(names(&shown.moved()), ["one"], "{op} {step}");
            let kept = std::fs::read_to_string(shown.moved().join("one")).unwrap();
            assert_eq!(kept, "sentinel", "{op} {step}");
            assert_eq!(
                (done.ok, done.failed, done.steps),
                (0, 2, Vec::new()),
                "{op} {step}"
            );
            assert!(
                done.note.contains("another item took its name"),
                "{op} {step}: {}",
                done.note
            );
        }
    }
}

// The link has its name and nothing has looked at it there yet, when someone else's symlink takes that name.
#[test]
fn outline_link_never_adopts_a_symlink_that_took_the_name_before_it_was_read() {
    for op in ["relative", "absolute", "hard"] {
        for swapped in [false, true] {
            let shown = shown("outline-link-adopt", false);
            let (leaf, aside) = (shown.path.join("one"), shown.root.join("aside"));
            let into = if swapped {
                shown.moved()
            } else {
                shown.path.clone()
            };
            let (swap, taken) = (shown.swap(), into.join("one"));
            test_hook::after_check(&leaf, 1, move || {
                if swapped {
                    swap();
                }
                std::fs::rename(&taken, &aside).unwrap();
                symlink("someone-elses", &taken).unwrap();
            });
            let done = opsdispatch::run_link_held(
                op,
                shown.sources(),
                shown.path.clone(),
                Policy::default(),
                None,
                Some(shown.selected()),
            );
            let foreign = || std::fs::read_link(into.join("one")).unwrap();
            assert_eq!(foreign(), Path::new("someone-elses"), "{op} {swapped}");
            assert!(done.note.contains("another item took"), "{}", done.note);
            let landed = usize::from(!swapped);
            assert_eq!((done.ok, done.failed), (landed, 2 - landed), "{op}");
            assert_eq!(done.steps.len(), landed, "{op} journaled the symlink");
            let kept = if swapped {
                vec!["one"]
            } else {
                vec!["one", "two"]
            };
            assert_eq!(names(&into), kept, "{op} {swapped}");
            let mut journal = Journal::new();
            journal.push(crate::backend::undo::Entry {
                op: "link".into(),
                steps: done.steps,
            });
            let _ = journal.undo();
            assert_eq!(names(&into), ["one"], "{op} {swapped}");
            assert_eq!(foreign(), Path::new("someone-elses"), "{op} {swapped}");
        }
    }
}

#[test]
fn outline_link_that_cannot_take_its_name_leaves_nothing_behind() {
    const EIO: i32 = 5;
    for op in ["relative", "absolute", "hard"] {
        let shown = shown("outline-link-unpublished", false);
        let one = vec![shown.sources().remove(0)];
        test_fail_renameat2(EIO);
        let done = opsdispatch::run_link_held(
            op,
            one,
            shown.path.clone(),
            Policy::default(),
            None,
            Some(shown.selected()),
        );
        assert_eq!(
            (done.ok, done.failed, done.steps),
            (0, 1, Vec::new()),
            "{op}"
        );
        assert!(empty(&shown.path), "{op}");
    }
}

// A link lands though its private name would not go: it counts, it is journaled once, and the line says where the other is.
#[test]
fn outline_link_that_keeps_a_second_name_is_landed_and_noted() {
    const EIO: i32 = 5;
    for op in ["relative", "absolute", "hard"] {
        let shown = shown("outline-link-twin", false);
        test_fail_renameat2(EOPNOTSUPP);
        faults::UNLINK.set(Some(EIO));
        let done = opsdispatch::run_link_held(
            op,
            shown.sources(),
            shown.path.clone(),
            Policy::default(),
            None,
            Some(shown.selected()),
        );
        assert_eq!((done.ok, done.failed, done.steps.len()), (2, 0, 2), "{op}");
        let (_, kept) = done.note.split_once("was kept as ").unwrap();
        assert!(Path::new(kept).starts_with(&shown.path), "{op}: {kept}");
        let id = |path: &Path| ItemIdentity::inspect(path).unwrap();
        assert!(
            id(Path::new(kept)).same_item(&id(&shown.path.join("one"))),
            "{op}"
        );
    }
}

// Nothing landed, and the refusal is the drive's own reason and where the unfinished link is.
#[test]
fn outline_link_that_fails_says_the_reason_and_where_the_stage_stayed() {
    const EIO: i32 = 5;
    const ENOSPC: i32 = 28;
    for unread in [false, true] {
        let shown = shown("outline-link-kept", false);
        if unread {
            faults::IDENTIFY.set(Some(EIO));
        } else {
            test_fail_renameat2(EOPNOTSUPP);
            test_fail_hard_link(Some(ENOSPC));
            faults::UNLINK.set(Some(EIO));
        }
        let done = opsdispatch::run_link_held(
            "absolute",
            vec![shown.sources().remove(0)],
            shown.path.clone(),
            Policy::default(),
            None,
            Some(shown.selected()),
        );
        assert_eq!((done.ok, done.failed, done.steps), (0, 1, Vec::new()));
        let why = if unread {
            "could not read"
        } else {
            "drive is full"
        };
        assert!(done.first_err.contains(why), "{}", done.first_err);
        let (_, kept) = done.note.split_once("link was kept as ").unwrap();
        assert!(Path::new(kept).symlink_metadata().is_ok(), "{kept}");
    }
}
