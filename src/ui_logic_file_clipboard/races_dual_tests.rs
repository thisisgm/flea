//! Two panes watch one clipboard, so the slower watcher may still name an older cut after a newer copy was reported or read.
use super::harness::{english, Pane};
use super::{PasteAsk, PendingPaste};
use crate::i18n::I18n;
use std::sync::OnceLock;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const T2: &str = "cccccccccccccccccccccccccccccccc";

// One report, answer or press, named by the side it reaches; the clipboard holds B throughout.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    LeftX,
    LeftA,
    LeftB,
    RightX,
    RightA,
    RightB,
    RightEnds,
    SetA,
    // The second publish's own answer: B's token, another one, or a refusal.
    SetB(&'static str),
    GetB,
}
use Step::*;

// One catalog load serves the thousands of runs below.
fn en() -> &'static I18n {
    static EN: OnceLock<I18n> = OnceLock::new();
    EN.get_or_init(english)
}

fn file(name: &str) -> Vec<String> {
    vec![format!("/files/{name}")]
}

fn press(pane: &mut Pane) {
    pane.paste(en(), PendingPaste::transfer("/dest"));
}

fn set(pane: &mut Pane, token: &str) {
    let ok = !token.is_empty();
    let mut session = pane.session.borrow_mut();
    let _ = session.on_set(en(), 1, ok, token, "refused");
}

fn step(left: &mut Pane, right: &mut Pane, step: Step) {
    match step {
        LeftX => left.changed("copy", vec!["/other/x".into()], "X"),
        RightX => right.changed("copy", vec!["/other/x".into()], "X"),
        LeftA => left.changed("cut", file("0"), A),
        LeftB => left.changed("copy", file("1"), B),
        RightA => right.changed("cut", file("0"), A),
        RightB => right.changed("copy", file("1"), B),
        RightEnds => right.watch_error(),
        SetA => set(left, A),
        SetB(token) => set(left, token),
        GetB => left.get_ok(en(), "copy", file("1"), B),
    }
}

// A cut, then a copy, both unanswered.
fn published() -> (Pane, Pane) {
    let mut left = Pane::new();
    let mut right = left.fork();
    right.on(2);
    left.clip(en(), true, Some(file("0")), vec![]);
    left.clip(en(), false, Some(file("1")), vec![]);
    (left, right)
}

// The left watcher names both, and the copy still waits for its answer.
fn held() -> (Pane, Pane) {
    let (mut left, mut right) = published();
    for each in [LeftX, SetA, LeftA, LeftB] {
        step(&mut left, &mut right, each);
    }
    assert_eq!(left.current().token, B);
    assert!(!left.session.borrow().reads_now(1), "it may be foreign");
    (left, right)
}

fn copies(pane: &Pane) -> bool {
    pane.asked.iter().all(|ask| {
        matches!(ask, PasteAsk::Transfer { op, paths, .. } if op == "copy" && paths == &["/files/1"])
    })
}

// Presses on the left, and answers the read with the copy where one is asked.
fn paste(left: &mut Pane, what: &str) {
    let asked = left.asked.len();
    press(left);
    if left.session.borrow().paste_waiting(1) {
        left.get_ok(en(), "copy", file("1"), B);
    }
    assert_eq!(left.asked.len(), asked + 1, "{what}");
    assert!(copies(left), "{what}: {:?}", left.asked);
}

// How many reads the left pane asked for.
fn reads(left: &Pane) -> usize {
    let asked = |line: &&String| line.contains("clipGet");
    left.sent.iter().filter(asked).count()
}

#[test]
fn a_late_cut_from_the_second_watcher_is_checked_once_and_never_pasted() {
    // The cut's answer comes on either side of the foreign files, which either watcher may name.
    let orders: [&[Step]; 4] = [
        &[LeftX, SetA, LeftA, LeftB, RightA, SetB(B)],
        &[SetA, LeftX, LeftA, LeftB, RightA, SetB(B)],
        &[LeftX, SetA, LeftA, LeftB, SetB(B), RightX, RightA],
        &[SetA, LeftX, LeftA, LeftB, RightX, SetB(B), RightA],
    ];
    for order in orders {
        for last in [None, Some(RightEnds), Some(RightB)] {
            let what = format!("{order:?} {last:?}");
            let (mut left, mut right) = published();
            for each in order.iter().chain(&last) {
                step(&mut left, &mut right, *each);
            }
            paste(&mut left, &what);
            let checks = usize::from(last != Some(RightB));
            assert_eq!(reads(&left), checks, "{what}");
            paste(&mut left, &what);
            step(&mut left, &mut right, RightB);
            paste(&mut left, &what);
            assert_eq!(reads(&left), checks, "{what}: settled");
        }
    }
}

#[test]
fn a_late_cut_around_the_read_never_reaches_a_retry() {
    for own in [B, T2, ""] {
        for order in interleave(&[&[GetB], &[SetB(own)], &[RightA]]) {
            let what = format!("{order:?}");
            let (mut left, mut right) = held();
            press(&mut left);
            assert!(left.asked.is_empty(), "nothing before the read");
            for each in order {
                step(&mut left, &mut right, each);
            }
            assert_eq!(left.asked.len(), 1, "{what}");
            paste(&mut left, &what);
            paste(&mut left, &what);
            assert_eq!(left.current().token, B, "{what}");
            assert!(left.session.borrow().reads_now(1), "{what}: settled");
        }
    }
}

// Every order of the items that keeps the order within each source.
fn interleave(sources: &[&[Step]]) -> Vec<Vec<Step>> {
    if sources.iter().all(|source| source.is_empty()) {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for at in 0..sources.len() {
        let Some((first, rest)) = sources[at].split_first() else {
            continue;
        };
        let mut left = sources.to_vec();
        left[at] = rest;
        for mut tail in interleave(&left) {
            tail.insert(0, *first);
            all.push(tail);
        }
    }
    all
}

// Presses after `pressed` steps, answers that read `late` steps on, and again at the end.
fn run(order: &[Step], pressed: usize, late: usize) {
    let what = || format!("{order:?} pressed {pressed} late {late}");
    let (mut left, mut right) = published();
    for at in 0..=order.len() {
        if at == pressed {
            press(&mut left);
        }
        if at == pressed + late && left.session.borrow().paste_waiting(1) {
            step(&mut left, &mut right, GetB);
        }
        if let Some(next) = order.get(at) {
            step(&mut left, &mut right, *next);
        }
    }
    assert!(copies(&left), "{}: {:?}", what(), left.asked);
    paste(&mut left, &what());
    paste(&mut left, &what());
    assert!(left.session.borrow().reads_now(1), "{}: settled", what());
    assert_eq!(left.session.borrow().pending_sets(), 0);
}

#[test]
fn no_order_of_two_watchers_ever_pastes_the_older_cut() {
    let foreign: [(&[Step], &[Step]); 3] = [
        (&[LeftX, LeftA, LeftB], &[RightA]),
        (&[LeftX, LeftA, LeftB], &[RightX, RightA]),
        (&[LeftA, LeftB], &[RightX, RightA]),
    ];
    let mut orders = 0;
    for (first, second) in foreign {
        for last in [None, Some(RightB), Some(RightEnds)] {
            let second: Vec<_> = second.iter().copied().chain(last).collect();
            for own in [B, T2, ""] {
                for order in interleave(&[first, &second, &[SetA, SetB(own)]]) {
                    orders += 1;
                    let steps = order.len();
                    // Every press where the copy is this window's own; elsewhere the presses that wait for every reply.
                    for pressed in 0..=steps {
                        let lates = if own == B { 0 } else { steps - pressed };
                        (lates..=steps - pressed).for_each(|late| run(&order, pressed, late));
                    }
                }
            }
        }
    }
    assert_eq!(orders, 3 * (60 + 2 * 210 + 210 + 2 * 560 + 90 + 2 * 210));
}

#[test]
fn a_copy_that_proves_foreign_is_read_again_where_an_old_cut_was_named() {
    for answer in [T2, ""] {
        let (mut left, mut right) = held();
        for each in [RightA, SetB(answer)] {
            step(&mut left, &mut right, each);
        }
        assert_eq!(left.current().token, B, "{answer:?}");
        assert!(!left.session.borrow().reads_now(1), "{answer:?}");
        // A read that fails still names the copy.
        press(&mut left);
        left.get_err(en());
        assert!(copies(&left), "{answer:?}: {:?}", left.asked);
        paste(&mut left, answer);
        assert!(left.session.borrow().reads_now(1), "{answer:?}: settled");
        let (mut left, mut right) = held();
        press(&mut left);
        for each in [GetB, RightA, SetB(answer)] {
            step(&mut left, &mut right, each);
        }
        assert!(!left.session.borrow().reads_now(1), "{answer:?}");
        paste(&mut left, answer);
        // The cut was offered again for real, and the read says so.
        let (mut left, mut right) = held();
        for each in [RightA, SetB(answer)] {
            step(&mut left, &mut right, each);
        }
        press(&mut left);
        left.get_ok(en(), "cut", file("0"), A);
        assert_eq!(left.pasted(), "move:/files/0", "{answer:?}");
    }
}

#[test]
fn a_foreign_copy_retires_the_old_ranks_so_a_later_offer_of_the_cut_applies() {
    for answer in [T2, ""] {
        let (mut left, mut right) = held();
        press(&mut left);
        step(&mut left, &mut right, GetB);
        step(&mut left, &mut right, SetB(answer));
        assert_eq!(left.pasted(), "copy:/files/1");
        // A publish that landed beside the read may be the newer of the two.
        let landed = !answer.is_empty();
        assert_eq!(left.session.borrow().reads_now(1), !landed, "{answer:?}");
        paste(&mut left, answer);
        assert!(left.session.borrow().reads_now(1), "{answer:?}");
        // The cut is offered again for real, which the read confirms.
        step(&mut left, &mut right, LeftA);
        press(&mut left);
        assert!(left.session.borrow().paste_waiting(1), "{answer:?}");
        left.get_ok(en(), "cut", file("0"), A);
        assert_eq!(left.pasted(), "move:/files/0", "{answer:?}");
    }
    // The copy is this window's own, but another owner came after it.
    let (mut left, mut right) = held();
    press(&mut left);
    step(&mut left, &mut right, GetB);
    left.changed("copy", vec!["/other/y".into()], "Y");
    step(&mut left, &mut right, SetB(B));
    assert_eq!(left.current().token, "Y");
    step(&mut left, &mut right, LeftA);
    press(&mut left);
    assert!(left.session.borrow().paste_waiting(1));
    left.get_ok(en(), "cut", file("0"), A);
    assert_eq!(left.pasted(), "move:/files/0");
}

#[test]
fn a_newer_local_copy_drops_whatever_was_still_held() {
    for read in [false, true] {
        let (mut left, mut right) = held();
        if read {
            press(&mut left);
            step(&mut left, &mut right, GetB);
        }
        step(&mut left, &mut right, RightA);
        left.clip(en(), false, Some(file("2")), vec![]);
        left.asked.clear();
        for each in [SetB(B), SetB(T2), RightA, RightB] {
            step(&mut left, &mut right, each);
            press(&mut left);
            if left.session.borrow().paste_waiting(1) {
                left.get_ok(en(), "copy", file("2"), T2);
            }
            assert_eq!(left.pasted(), "copy:/files/2", "read {read}: {each:?}");
            assert_eq!(left.current().paths, file("2"), "read {read}: {each:?}");
        }
        assert_eq!(left.current().token, T2);
    }
}
