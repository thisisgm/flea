//! What a press may trust with no read of the clipboard first: never a report queued before the last read, and never a copy whose place on the clipboard is unknown.
use super::harness::{english, Pane};
use super::{Clip, EntryHandle, PendingPaste};

fn file(name: &str) -> Vec<String> {
    vec![format!("/files/{name}")]
}

fn copy(pane: &mut Pane, moving: bool, name: &str) {
    pane.clip(&english(), moving, Some(file(name)), vec![]);
}

fn answer(pane: &mut Pane, token: &str) {
    let mut session = pane.session.borrow_mut();
    let ok = !token.is_empty();
    let _ = session.on_set(&english(), pane.backend, ok, token, "refused");
}

fn press(pane: &mut Pane) {
    pane.paste(&english(), PendingPaste::transfer("/dest"));
}

// A press asks the clipboard first and pastes what the read names; the next one knows it, with the watch up and no publish left.
fn reads_first(pane: &mut Pane, clip: &str, name: &str, token: &str) {
    let asked = pane.asked.len();
    press(pane);
    assert_eq!(pane.asked.len(), asked, "nothing before the read");
    assert!(pane.session.borrow().paste_waiting(pane.backend));
    pane.get_ok(&english(), clip, file(name), token);
    let op = if clip == "cut" { "move" } else { clip };
    assert_eq!(pane.pasted(), format!("{op}:/files/{name}"));
    if !pane.watch_failed() && pane.session.borrow().pending_sets() == 0 {
        press(pane);
        assert_eq!(pane.asked.len(), asked + 2, "settled");
    }
}

fn two() -> (Pane, Pane) {
    let left = Pane::new();
    let mut right = left.fork();
    right.on(2);
    (left, right)
}

#[test]
fn a_report_queued_before_the_read_is_checked_when_the_watch_comes_up() {
    let mut pane = Pane::new();
    // The watch has yet to say its first line, which it queued before the newer copy.
    pane.watch_error();
    reads_first(&mut pane, "copy", "b", "B");
    pane.changed("cut", file("a"), "A");
    assert!(!pane.watch_failed());
    reads_first(&mut pane, "copy", "b", "B");
    // One that names what was read is back for good.
    pane.watch_error();
    pane.changed("copy", file("b"), "B");
    assert!(pane.session.borrow().reads_now(1));
}

#[test]
fn a_spent_cut_named_again_as_the_watch_comes_back_is_never_moved_unread() {
    let mut pane = Pane::new();
    pane.watch_error();
    reads_first(&mut pane, "cut", "a", "A");
    let (cut, entry) = pane.captured();
    pane.session.borrow_mut().spent(&cut, &entry, true);
    pane.changed("cut", file("a"), "A");
    reads_first(&mut pane, "copy", "b", "B");
}

#[test]
fn a_refused_copy_is_checked_once_the_other_pane_published() {
    let (mut left, mut right) = two();
    copy(&mut left, false, "0");
    copy(&mut right, false, "1");
    answer(&mut right, "");
    assert!(right.session.borrow().reads_now(2), "it lives here alone");
    answer(&mut left, "own-0");
    assert!(!right.session.borrow().held_alone());
    reads_first(&mut right, "copy", "0", "own-0");
}

#[test]
fn a_pending_copy_is_checked_once_another_owner_may_have_replaced_it() {
    let (mut left, mut right) = two();
    copy(&mut left, true, "9");
    copy(&mut left, false, "0");
    copy(&mut right, false, "2");
    answer(&mut left, "own-9");
    assert!(!right.session.borrow().reads_now(2), "either came last");
    right.changed("copy", file("2"), "own-2");
    right.changed("copy", file("0"), "foreign");
    answer(&mut left, "own-0");
    reads_first(&mut right, "copy", "0", "foreign");
}

#[test]
fn a_report_taken_for_an_older_copy_counts_once_the_answer_disproves_it() {
    for token in ["own-0", ""] {
        let mut pane = Pane::new();
        copy(&mut pane, true, "0");
        copy(&mut pane, false, "1");
        pane.changed("cut", file("0"), "foreign");
        assert!(
            pane.session.borrow().reads_now(1),
            "it may be the older copy"
        );
        answer(&mut pane, token);
        assert!(!pane.session.borrow().reads_now(1), "{token:?}");
        reads_first(&mut pane, "cut", "0", "foreign");
    }
}

#[test]
fn a_copy_whose_backend_ended_unanswered_is_checked_first() {
    for older in [false, true] {
        let (mut left, mut right) = two();
        copy(&mut right, false, "b");
        if older {
            // The copy that ended unanswered may have landed after this one.
            copy(&mut left, false, "c");
        }
        right.session.borrow_mut().disconnected(2);
        if older {
            answer(&mut left, "own-c");
        }
        assert!(!left.watch_failed());
        assert!(!left.session.borrow().reads_now(1), "older {older}");
        reads_first(&mut left, "cut", "a", "A");
    }
}

#[test]
fn a_read_beside_a_publish_never_outranks_it_unread() {
    // The read may see the clipboard before the publish or after it, whichever is answered first.
    for set_first in [false, true] {
        for seen in ["old", "own-0"] {
            let mut pane = Pane::new();
            copy(&mut pane, false, "0");
            copy(&mut pane, false, "1");
            answer(&mut pane, "own-0");
            pane.changed("cut", file("old"), "old");
            press(&mut pane);
            assert!(pane.session.borrow().paste_waiting(1));
            if set_first {
                answer(&mut pane, "own-1");
            }
            match seen {
                "old" => pane.get_ok(&english(), "cut", file("old"), "old"),
                _ => pane.get_ok(&english(), "copy", file("0"), "own-0"),
            }
            if !set_first {
                answer(&mut pane, "own-1");
            }
            reads_first(&mut pane, "copy", "1", "own-1");
        }
    }
    // A read that names the publish came after it.
    for set_first in [false, true] {
        let mut pane = Pane::new();
        copy(&mut pane, false, "0");
        pane.changed("cut", file("old"), "old");
        press(&mut pane);
        if set_first {
            answer(&mut pane, "own-0");
        }
        pane.get_ok(&english(), "copy", file("0"), "own-0");
        if !set_first {
            answer(&mut pane, "own-0");
        }
        assert!(pane.session.borrow().reads_now(1), "set first {set_first}");
    }
}

#[test]
fn a_read_asked_before_a_copy_may_still_name_what_replaced_it() {
    let mut pane = Pane::new();
    pane.watch_error();
    press(&mut pane);
    copy(&mut pane, false, "0");
    answer(&mut pane, "own-0");
    pane.get_ok(&english(), "cut", file("a"), "A");
    pane.changed("copy", file("0"), "own-0");
    reads_first(&mut pane, "cut", "a", "A");
}

// The paste this pane made of the cut runs to its end, which sends its clear.
fn spend(pane: &mut Pane, (cut, entry): &(Clip, EntryHandle)) {
    let outs = pane.session.borrow_mut().spent(cut, entry, true);
    pane.apply(outs);
    assert!(pane.sent.last().unwrap().contains("clipClear"));
}

fn trusted(left: &Pane, right: &Pane) -> [bool; 2] {
    [left, right].map(|pane| pane.session.borrow().reads_now(pane.backend))
}

#[test]
fn a_slower_watcher_never_brings_a_spent_cut_back_unread() {
    // Another Flea window's cut has a token and any other program's has none.
    for token in ["F", ""] {
        let (mut left, mut right) = two();
        left.changed("cut", file("a"), token);
        press(&mut left);
        assert_eq!(left.pasted(), "move:/files/a");
        let cut = left.captured();
        spend(&mut left, &cut);
        assert!(left.current().is_empty());
        right.changed("cut", file("a"), token);
        assert_eq!(trusted(&left, &right), [false; 2], "{token:?}");
        reads_first(&mut right, "copy", "b", "B");
    }
}

#[test]
fn a_read_from_before_the_clear_never_brings_a_spent_cut_back_unread() {
    // The other pane asks before the spend, or after it while the clear still runs.
    for own in [true, false] {
        for asked_first in [true, false] {
            let (mut left, mut right) = two();
            right.watch_error();
            if own {
                copy(&mut left, true, "a");
                answer(&mut left, "F");
            } else {
                left.changed("cut", file("a"), "F");
            }
            press(&mut left);
            let cut = left.captured();
            if asked_first {
                press(&mut right);
            }
            spend(&mut left, &cut);
            if !asked_first {
                press(&mut right);
            }
            right.get_ok(&english(), "cut", file("a"), "F");
            right.changed("cut", file("a"), "F");
            let what = format!("own {own} asked first {asked_first}");
            assert_eq!(trusted(&left, &right), [false; 2], "{what}");
            // The clear is answered as soon as its owner is told to end, which may be later still.
            let said = left.session.borrow_mut().on_clear(&english(), true, "");
            assert!(said.is_empty());
            press(&mut left);
            left.get_ok(&english(), "cut", file("a"), "F");
            assert_eq!(trusted(&left, &right), [false; 2], "{what}: cleared");
            reads_first(&mut left, "copy", "b", "B");
        }
    }
}

#[test]
fn a_spent_cut_is_never_moved_after_a_read_that_does_not_name_it() {
    let (mut left, mut right) = two();
    left.changed("cut", file("a"), "F");
    press(&mut left);
    let cut = left.captured();
    spend(&mut left, &cut);
    right.changed("cut", file("a"), "F");
    press(&mut right);
    right.get_err(&english());
    assert_eq!(right.pasted(), "image", "what an empty selection asks for");
    assert!(right.current().is_empty());
}

#[test]
fn a_cut_spent_before_its_answer_is_never_trusted_by_its_late_token() {
    let (mut left, mut right) = two();
    copy(&mut left, true, "a");
    press(&mut left);
    let cut = left.captured();
    spend(&mut right, &cut);
    assert_eq!(
        right.sent.last().unwrap(),
        r#"{"c":"clipClear","cut":["/files/a"]}"#
    );
    // The other backend cleared before this one published, so the cut is there to stay.
    answer(&mut left, "own-a");
    left.changed("cut", file("a"), "own-a");
    right.changed("cut", file("a"), "own-a");
    assert_eq!(trusted(&left, &right), [false; 2]);
    press(&mut left);
    left.get_ok(&english(), "cut", file("a"), "own-a");
    assert_eq!(trusted(&left, &right), [false; 2], "read");
    // So it is where another selection hid the cut before the spend.
    let (mut left, mut right) = two();
    copy(&mut left, true, "a");
    let cut = left.captured();
    right.changed("copy", file("x"), "X");
    left.changed("copy", file("x"), "X");
    spend(&mut right, &cut);
    answer(&mut left, "own-a");
    left.changed("cut", file("a"), "own-a");
    right.changed("cut", file("a"), "own-a");
    assert_eq!(left.current().token, "own-a");
    assert_eq!(trusted(&left, &right), [false; 2], "hidden");
    // The same files cut once more are a cut of their own.
    copy(&mut left, true, "a");
    answer(&mut left, "own-b");
    left.changed("cut", file("a"), "own-b");
    assert!(left.session.borrow().reads_now(1));
}

#[test]
fn a_cut_named_twice_is_checked_once_its_first_capture_is_spent() {
    let (mut left, mut right) = two();
    left.changed("cut", file("a"), "");
    press(&mut left);
    let cut = left.captured();
    // The second report cannot tell this offer from another of the same files.
    right.changed("cut", file("a"), "");
    assert!(left.session.borrow().capture() != cut.1);
    spend(&mut left, &cut);
    assert_eq!(trusted(&left, &right), [false; 2]);
    reads_first(&mut left, "copy", "b", "B");
}

#[test]
fn a_newer_copy_stays_trusted_across_an_older_spend() {
    let mut pane = Pane::new();
    copy(&mut pane, true, "a");
    answer(&mut pane, "own-a");
    let cut = pane.captured();
    copy(&mut pane, false, "b");
    answer(&mut pane, "own-b");
    spend(&mut pane, &cut);
    assert!(pane.session.borrow().reads_now(1));
    assert_eq!(pane.current().token, "own-b");
}

#[test]
fn a_spend_leaves_what_was_asked_or_copied_before_it_in_doubt() {
    let (mut left, mut right) = two();
    right.watch_error();
    left.changed("cut", file("a"), "F");
    press(&mut left);
    let cut = left.captured();
    press(&mut right);
    spend(&mut left, &cut);
    right.get_ok(&english(), "copy", file("b"), "B");
    assert_eq!(trusted(&left, &right), [false; 2], "asked");
    // A clear by files takes every cut of them published by then.
    let mut pane = Pane::new();
    copy(&mut pane, true, "a");
    let cut = pane.captured();
    copy(&mut pane, true, "a");
    assert!(pane.session.borrow().reads_now(1));
    spend(&mut pane, &cut);
    assert!(!pane.session.borrow().reads_now(1), "copied");
    assert_eq!(pane.current().paths, file("a"));
}
