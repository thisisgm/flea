//! One watcher in order: files another owner offers while this window's own copies wait for their answers, then an older cut offered again for real.
use super::harness::{english, Pane};
use super::PendingPaste;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccc";
const T: &str = "dddddddddddddddddddddddddddddddd";

fn file(at: usize) -> Vec<String> {
    vec![format!("/files/{at}")]
}

// A cut, then copies up to `sets` publishes, all unanswered, under another owner's files.
fn published(sets: usize) -> Pane {
    let mut pane = Pane::new();
    for at in 0..sets {
        pane.clip(&english(), at == 0, Some(file(at)), vec![]);
    }
    pane.changed("copy", vec!["/other/x".into()], "X");
    pane
}

// The cut is answered and named, so it shows.
fn cut_shown(sets: usize) -> Pane {
    let mut pane = published(sets);
    answer(&mut pane, A);
    pane.changed("cut", file(0), A);
    assert_eq!(pane.current().token, A);
    pane
}

fn answer(pane: &mut Pane, token: &str) {
    let mut session = pane.session.borrow_mut();
    let ok = !token.is_empty();
    let _ = session.on_set(&english(), pane.backend, ok, token, "refused");
}

fn press(pane: &mut Pane) {
    pane.paste(&english(), PendingPaste::transfer("/dest"));
}

// The clipboard holds the cut: a press moves it, unread only where the window already knows.
fn pastes_the_cut(pane: &mut Pane, what: &str) {
    for _ in 0..2 {
        let asked = pane.asked.len();
        press(pane);
        if pane.session.borrow().paste_waiting(pane.backend) {
            pane.get_ok(&english(), "cut", file(0), A);
        }
        assert_eq!(pane.asked.len(), asked + 1, "{what}");
        assert_eq!(pane.pasted(), "move:/files/0", "{what}");
    }
}

#[test]
fn a_cut_offered_again_after_many_foreign_copies_is_never_lost() {
    for copies in [1, 2, 3, 20_000] {
        for own in [T, "", "copy-0", "last"] {
            let mut pane = cut_shown(2);
            for at in 0..copies {
                pane.changed("copy", file(1), &format!("copy-{at}"));
            }
            pane.changed("cut", file(0), A);
            let last = format!("copy-{}", copies - 1);
            let own = if own == "last" { &last } else { own };
            answer(&mut pane, own);
            pastes_the_cut(&mut pane, &format!("{copies} copies, answered {own:?}"));
        }
    }
}

#[test]
fn a_cut_offered_again_after_two_awaited_copies_is_never_lost() {
    for second in [T, "", B] {
        for third in ["third", "", C] {
            for read in [false, true] {
                let what = format!("{second:?} {third:?} read {read}");
                let mut pane = cut_shown(3);
                pane.changed("copy", file(1), B);
                if read {
                    press(&mut pane);
                    pane.get_ok(&english(), "copy", file(1), B);
                    assert_eq!(pane.pasted(), "copy:/files/1", "{what}");
                }
                pane.changed("copy", file(2), C);
                pane.changed("cut", file(0), A);
                answer(&mut pane, second);
                answer(&mut pane, third);
                pastes_the_cut(&mut pane, &what);
            }
        }
    }
}

#[test]
fn a_foreign_read_retires_the_publishes_answered_after_it() {
    for third in [T, ""] {
        let mut pane = published(3);
        pane.changed("copy", file(2), C);
        press(&mut pane);
        pane.get_ok(&english(), "copy", file(2), C);
        assert_eq!(pane.pasted(), "copy:/files/2");
        for token in [A, B, third] {
            answer(&mut pane, token);
        }
        // Another owner offers this window's two older copies again, the newer one first.
        pane.changed("copy", file(1), B);
        pane.changed("cut", file(0), A);
        pastes_the_cut(&mut pane, third);
    }
}

#[test]
fn a_slower_watcher_repeating_a_copy_never_hides_the_cut_offered_after_it() {
    for own in [T, "", B] {
        for read in [false, true] {
            let what = format!("{own:?} read {read}");
            let mut left = cut_shown(2);
            let mut right = left.fork();
            right.on(2);
            left.changed("copy", file(1), B);
            if read {
                press(&mut left);
            }
            left.changed("cut", file(0), A);
            right.changed("copy", file(1), B);
            if read {
                left.get_ok(&english(), "copy", file(1), B);
            }
            answer(&mut left, own);
            pastes_the_cut(&mut left, &what);
        }
    }
}
