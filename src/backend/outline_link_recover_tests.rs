//! The item a failed Replace by link, or a failed redo of one, left in the Trash: undo returns it to its own folder or
//! not at all, and no redo follows.
use super::*;

// Every way the folder is reached, in this session's journal and in the shared one.
fn each_journal(mut check: impl FnMut(Way, bool, &str)) {
    for way in [Way::Held, Way::Alias] {
        for shared in [false, true] {
            check(way, shared, &format!("{way:?} {shared}"));
        }
    }
}

// The redo was refused and could not put `one` back, since someone's file has its name in A.
fn stranded(way: Way, shared: bool) -> Replaced {
    let mut made = replaced("hard", way, shared);
    made.journal.undo().unwrap();
    faults::after_mkdir(made.edit_and_take("one"));
    let refused = made.redo().unwrap_err();
    assert!(refused.msg.ends_with(STILL_IN_TRASH), "{}", refused.msg);
    made
}

impl Replaced {
    // The original is in the Trash with its record, and someone's file is where it was in the folder that left.
    #[track_caller]
    fn original_stays_in_the_trash(&self, what: &str) {
        assert_eq!(read(&self.at("Trash/files/one")), "original", "{what}");
        assert_eq!(names(&self.at("Trash/info")), ["one.trashinfo"], "{what}");
        assert_eq!(names(&self.shown.moved()), ["one"], "{what}");
        assert_eq!(read(&self.shown.moved().join("one")), "second", "{what}");
    }

    // An empty folder has the name A, and neither undo nor redo puts anything in it.
    #[track_caller]
    fn nothing_reaches_the_new_folder(&mut self, what: &str) {
        let undone = self.journal.undo_with_progress(None);
        assert!(names(&self.at("A")).is_empty(), "{what} reached the new A");
        self.original_stays_in_the_trash(what);
        let refused = undone.unwrap_err();
        assert_eq!(
            refused.error.msg,
            "its folder was replaced, so undo left it in the Trash",
            "{what}"
        );
        assert!(refused.progress.retry, "{what}");
        assert_eq!(refused.error.path, text(&self.shown.path.join("one")), "{what}");
        assert!(self.redo().is_err(), "{what}");
        assert!(names(&self.at("A")).is_empty(), "{what}");
        self.original_stays_in_the_trash(what);
    }
}

// Where the first link of a Replace fails: before it has its name, or after, when its held folder lost its own.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fails {
    Unplaced,
    TakenBack,
}

// Someone's file takes the name before the original can return to it. TakenBack leaves A as was-A and an empty A.
fn refused_at_first(way: Way, fails: Fails, shared: bool) -> Replaced {
    let mut made = replaced("hard", way, shared);
    made.journal.undo().unwrap();
    let sources = vec![text(&made.at("one"))];
    let policy = made.shown.replacing(&sources);
    let selected = (way == Way::Held).then(|| made.shown.selected());
    if fails == Fails::Unplaced {
        let taken = made.at("A/one");
        faults::after_mkdir(move |_| std::fs::write(taken, "second").unwrap());
    } else {
        let taken = made.shown.moved().join("one");
        test_hook::after_check(&made.shown.path.join("one"), 1, made.swap());
        faults::after_claim(move |_| std::fs::write(taken, "second").unwrap());
    }
    let dest = made.shown.path.clone();
    let done = run_link_held("hard", sources, dest, policy, None, selected);
    assert_eq!((done.ok, done.failed), (0, 1), "{}", done.note);
    let steps = done.steps;
    assert!(matches!(&steps[..], [Step::Trashed(_)]), "{steps:?}");
    let op = "link".to_string();
    made.journal.push(Entry { op, steps });
    made
}

// A folder reached by name is not held, so it is never the reason a link is taken back.
fn each_first_failure(mut check: impl FnMut(Replaced, Fails, &str)) {
    for (way, fails) in [
        (Way::Held, Fails::Unplaced),
        (Way::Alias, Fails::Unplaced),
        (Way::Held, Fails::TakenBack),
    ] {
        for shared in [false, true] {
            let made = refused_at_first(way, fails, shared);
            check(made, fails, &format!("{way:?} {fails:?} {shared}"));
        }
    }
}

#[test]
fn undo_never_returns_an_original_a_first_replace_left_in_the_trash_to_a_new_folder() {
    each_first_failure(|mut made, fails, what| {
        if fails == Fails::Unplaced {
            made.swap()();
        }
        made.nothing_reaches_the_new_folder(what);
    });
}

// That undo was a recovery and not a link, so a redo has nothing to do and the original is not trashed again.
#[test]
fn redo_never_trashes_an_original_that_undo_recovered_from_a_first_replace() {
    each_first_failure(|mut made, fails, what| {
        let (folder, taken) = (made.at("A"), made.at("A/one"));
        made.shown.root.assert_contains(&taken);
        if fails == Fails::TakenBack {
            std::fs::remove_dir(&folder).unwrap();
            std::fs::rename(made.shown.moved(), &folder).unwrap();
        }
        std::fs::remove_file(&taken).unwrap();
        assert_eq!(made.journal.undo().unwrap(), "link", "{what}");
        made.original_is_back_in(&folder, what);
        let redone = made.redo();
        made.original_is_back_in(&folder, what);
        assert_eq!(redone.unwrap_err().msg, "there is nothing to redo");
    });
}

// A becomes was-A and an empty folder takes the name A, before undo looks for the folder the original was in.
#[test]
fn undo_never_returns_an_original_a_redo_left_in_the_trash_to_a_new_folder() {
    each_journal(|way, shared, what| {
        let mut made = stranded(way, shared);
        made.swap()();
        made.nothing_reaches_the_new_folder(what);
    });
}

// The name A leads nowhere: an ordinary restore would make a folder there, and this one does not.
#[test]
fn undo_makes_no_folder_for_an_original_a_redo_left_in_the_trash() {
    each_journal(|way, shared, what| {
        let mut made = stranded(way, shared);
        made.shown.root.assert_contains(&made.at("A"));
        std::fs::rename(made.at("A"), made.shown.moved()).unwrap();
        let undone = made.journal.undo_with_progress(None);
        assert!(made.at("A").symlink_metadata().is_err(), "{what}");
        made.original_stays_in_the_trash(what);
        let refused = undone.unwrap_err();
        assert!(refused.error.msg.ends_with(STILL_IN_TRASH), "{}", refused.error.msg);
        assert!(refused.progress.retry, "{what}");
    });
}

// The name is still taken in the right folder.
#[test]
fn undo_leaves_the_file_that_has_the_name_of_an_original_a_redo_left_in_the_trash() {
    each_journal(|way, shared, what| {
        let mut made = stranded(way, shared);
        let refused = made.journal.undo_with_progress(None).unwrap_err();
        assert_eq!(refused.error.msg, RESTORE_TAKEN, "{what}");
        assert!(refused.progress.retry, "{what}");
        assert_eq!(refused.error.path, text(&made.shown.path.join("one")), "{what}");
        assert_eq!(read(&made.at("A/one")), "second", "{what}");
        assert_eq!(read(&made.at("Trash/files/one")), "original", "{what}");
    });
}

// `one` was made again before `two` failed. Undo brings both originals back, and redo has only `one` to do again.
#[test]
fn redo_after_a_recovery_repeats_the_whole_pairs_of_its_batch_and_nothing_else() {
    each_journal(|way, shared, what| {
        let mut made = both_replaced(way, shared);
        made.journal.undo().unwrap();
        let second = made.edit_and_take("two");
        faults::after_mkdir(move |_| faults::after_mkdir(second));
        let refused = made.redo().unwrap_err();
        assert!(refused.msg.ends_with(STILL_IN_TRASH), "{}", refused.msg);
        assert_eq!(read(&made.at("A/one")), "one", "{what}");
        assert_eq!(read(&made.at("A/two")), "second", "{what}");
        assert_eq!(made.trashed(), ["one", "two"], "{what}");
        let taken = made.at("A/two");
        made.shown.root.assert_contains(&taken);
        std::fs::remove_file(&taken).unwrap();
        for _ in 0..2 {
            assert_eq!(made.journal.undo().unwrap(), "link", "{what}");
            assert_eq!(read(&made.at("A/one")), "original", "{what}");
            assert_eq!(read(&taken), "original", "{what}");
            assert!(made.trashed().is_empty(), "{what}");
            assert_eq!(made.redo().unwrap(), "link", "{what}");
            assert_eq!(read(&made.at("A/one")), "one", "{what}");
            assert_eq!(read(&taken), "original", "{what} trashed it again");
            assert_eq!(made.trashed(), ["one"], "{what}");
        }
    });
}
