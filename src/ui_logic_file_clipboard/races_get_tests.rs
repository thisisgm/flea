//! tests/js/clipboardraces.js, the fallback-get half: foreign selections that land while a read is out, two reads at once, and reads that outlive their sets.
use super::harness::{english, Pane};

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|item| item.to_string()).collect()
}

#[test]
fn a_newer_watcher_selection_survives_an_older_read() {
    let en = english();
    let mut pane = Pane::new();
    let mut other = pane.fork();
    other.on(2);
    pane.changed("copy", paths(&["/foreign/a"]), "foreign-a");
    pane.watch_error();
    pane.paste(&en, super::PendingPaste::transfer("/dest"));
    assert!(pane.asked.is_empty());
    let generation = pane.session.borrow().generation();
    other.changed("cut", paths(&["/foreign/b"]), "foreign-b");
    let held = pane.current();
    assert_eq!(pane.session.borrow().generation(), generation + 1);
    pane.get_ok(&en, "copy", paths(&["/foreign/a"]), "foreign-a");
    assert_eq!(pane.current(), held);
    assert_eq!(other.current(), held);
    assert_eq!(pane.pasted(), "move:/foreign/b");
    // The read named the older files after that report, so the next paste checks.
    other.paste(&en, super::PendingPaste::transfer("/dest"));
    assert!(other.asked.is_empty());
    other.get_ok(&en, "cut", paths(&["/foreign/b"]), "foreign-b");
    assert_eq!(other.pasted(), "move:/foreign/b");
}

#[test]
fn two_reads_serve_the_newer_selection_first_or_last() {
    let en = english();
    for newer_first in [false, true] {
        let mut pane = Pane::new();
        let mut other = pane.fork();
        other.on(2);
        pane.watch_error();
        other.watch_error();
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        other.paste(&en, super::PendingPaste::transfer("/dest"));
        assert!(pane.asked.is_empty() && other.asked.is_empty());
        assert_eq!(pane.sent[0], r#"{"c":"clipGet"}"#);
        assert_eq!(other.sent[0], r#"{"c":"clipGet"}"#);
        if newer_first {
            other.get_ok(&en, "cut", paths(&["/read/b"]), "read-b");
            let held = pane.current();
            pane.get_ok(&en, "copy", paths(&["/read/a"]), "read-a");
            assert_eq!(pane.current(), held);
            assert_eq!(other.current(), held);
        } else {
            pane.get_ok(&en, "copy", paths(&["/read/a"]), "read-a");
            assert_eq!(pane.pasted(), "copy:/read/a");
            other.get_ok(&en, "cut", paths(&["/read/b"]), "read-b");
            assert_eq!(other.pasted(), "move:/read/b");
        }
        assert_eq!(pane.current().token, "read-b");
        assert_eq!(pane.session.borrow().pending_gets(), 0);
        assert_eq!(other.pasted(), "move:/read/b");
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        pane.get_ok(&en, "cut", paths(&["/read/b"]), "read-b");
        assert_eq!(pane.pasted(), "move:/read/b");
    }
}

#[test]
fn a_read_from_before_a_set_never_pastes_old_files() {
    let en = english();
    let mut pane = Pane::new();
    let mut other = pane.fork();
    other.on(2);
    pane.changed("copy", paths(&["/pending/a"]), "pending-a");
    other.watch_error();
    pane.clip(&en, true, Some(paths(&["/pending/b"])), vec![]);
    let held = pane.current();
    let sent = other.sent.len();
    other.paste(&en, super::PendingPaste::transfer("/dest"));
    assert_eq!(other.sent.len(), sent);
    assert_eq!(other.pasted(), "move:/pending/b");
    other.get_ok(&en, "copy", paths(&["/pending/a"]), "pending-a");
    assert_eq!(pane.current(), held);
    assert_eq!(other.current(), held);
    assert_eq!(other.pasted(), "move:/pending/b");
    pane.set_ok("pending-b");
    pane.changed("cut", paths(&["/pending/b"]), "pending-b");
    other.changed("cut", paths(&["/pending/b"]), "pending-b");
    let asked = other.asked.len();
    other.paste(&en, super::PendingPaste::transfer("/dest"));
    assert_eq!(other.asked.len(), asked + 1);
    assert_eq!(other.pasted(), "move:/pending/b");
    assert_eq!(pane.current().token, "pending-b");
}

#[test]
fn an_equal_path_foreign_copy_stays_authoritative() {
    let en = english();
    let mut pane = Pane::new();
    pane.clip(&en, false, Some(paths(&["/shared/f"])), vec![]);
    pane.changed("copy", paths(&["/shared/f"]), "foreign-token");
    pane.set_ok("local-token");
    assert_eq!(pane.current().token, "foreign-token");
}

#[test]
fn a_later_none_retires_an_earlier_deferred_selection() {
    let en = english();
    let mut pane = Pane::new();
    pane.clip(&en, true, Some(paths(&["/shared/new"])), vec![]);
    pane.changed("cut", paths(&["/shared/new"]), "deferred-foreign");
    pane.changed("none", Vec::new(), "");
    pane.set_ok("new-local");
    assert!(pane.current().is_empty());
}

#[test]
fn replaying_an_early_echo_cannot_revive_a_failed_watcher() {
    let en = english();
    let mut pane = Pane::new();
    pane.clip(&en, true, Some(paths(&["/shared/error"])), vec![]);
    pane.changed("cut", paths(&["/shared/error"]), "deferred-own");
    pane.watch_error();
    pane.set_ok("deferred-own");
    pane.paste(&en, super::PendingPaste::transfer("/dest"));
    assert_eq!(pane.sent.last().unwrap(), r#"{"c":"clipGet"}"#);
}

// Answers the oldest unanswered publish, refused where it has no token.
fn answer_set(pane: &mut Pane, token: &str) {
    let ok = !token.is_empty();
    let _ = pane
        .session
        .borrow_mut()
        .on_set(&english(), 1, ok, token, "refused");
}

#[test]
fn a_displaced_copy_never_costs_a_read_its_answer() {
    let en = english();
    // How many copies were displaced, and how many of them are answered before the read.
    for (copies, first) in [(1, 0), (1, 1), (2, 0), (2, 1), (2, 2)] {
        for tokens in [["own-0", "own-1"], ["", ""]] {
            let what = format!("{first} of {copies} first, {tokens:?}");
            let mut pane = Pane::new();
            for copy in 0..copies {
                pane.clip(
                    &en,
                    false,
                    Some(paths(&[&format!("/files/{copy}")])),
                    vec![],
                );
            }
            pane.changed("cut", paths(&["/old/a"]), "A");
            pane.watch_error();
            pane.paste(&en, super::PendingPaste::transfer("/dest"));
            assert_eq!(pane.sent.last().unwrap(), r#"{"c":"clipGet"}"#, "{what}");
            tokens[..first]
                .iter()
                .for_each(|token| answer_set(&mut pane, token));
            let revision = pane.session.borrow().revision();
            pane.get_ok(&en, "cut", paths(&["/other/b"]), "B");
            assert_eq!(pane.pasted(), "move:/other/b", "{what}");
            let (held, entry) = pane.captured();
            tokens[first..copies]
                .iter()
                .for_each(|token| answer_set(&mut pane, token));
            assert_eq!(pane.session.borrow().pending_sets(), 0, "{what}");
            assert_eq!(
                pane.captured(),
                (held, entry),
                "{what}: a late answer moves nothing"
            );
            assert_eq!(pane.session.borrow().revision(), revision + 1, "{what}");
        }
    }
}

#[test]
fn an_echo_held_before_the_read_never_replaces_its_answer() {
    let en = english();
    for set_first in [false, true] {
        let mut pane = Pane::new();
        pane.clip(&en, false, Some(paths(&["/shared/f"])), vec![]);
        pane.changed("cut", paths(&["/old/a"]), "A");
        pane.changed("copy", paths(&["/shared/f"]), "foreign-echo");
        pane.watch_error();
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        if set_first {
            pane.set_ok("local");
        }
        pane.get_ok(&en, "cut", paths(&["/other/b"]), "B");
        if !set_first {
            pane.set_ok("local");
        }
        assert_eq!(pane.pasted(), "move:/other/b", "set first: {set_first}");
        assert_eq!(pane.current().token, "B", "set first: {set_first}");
    }
}

#[test]
fn an_echo_held_after_the_read_was_asked_outranks_its_answer() {
    let en = english();
    for set_first in [false, true] {
        let mut pane = Pane::new();
        pane.clip(&en, false, Some(paths(&["/shared/f"])), vec![]);
        pane.changed("cut", paths(&["/old/a"]), "A");
        pane.watch_error();
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        pane.changed("copy", paths(&["/shared/f"]), "newer-echo");
        if set_first {
            pane.set_ok("local");
        }
        pane.get_ok(&en, "cut", paths(&["/old/b"]), "B");
        if !set_first {
            pane.set_ok("local");
        }
        assert_eq!(pane.current().token, "newer-echo", "set first: {set_first}");
    }
}

// The three replies one displaced copy still owes, in every order they can arrive.
const ORDERS: [[&str; 3]; 6] = [
    ["changed", "set", "get"],
    ["changed", "get", "set"],
    ["set", "changed", "get"],
    ["set", "get", "changed"],
    ["get", "changed", "set"],
    ["get", "set", "changed"],
];

#[test]
fn a_displaced_copy_named_again_is_what_every_press_pastes() {
    let en = english();
    // The set's own answer: the token the watcher and the read name, another one, or a refusal.
    for answer in ["T", "T2", ""] {
        for order in ORDERS {
            let mut pane = Pane::new();
            pane.clip(&en, false, Some(paths(&["/files/0"])), vec![]);
            pane.changed("cut", paths(&["/old/a"]), "A");
            pane.watch_error();
            let press = |pane: &mut Pane| {
                pane.paste(&en, super::PendingPaste::transfer("/dest"));
            };
            press(&mut pane);
            let revision = pane.session.borrow().revision();
            for (at, reply) in order.into_iter().enumerate() {
                let what = format!("{answer:?} {order:?} after {reply}");
                let asked = pane.asked.len();
                match reply {
                    "changed" => pane.changed("copy", paths(&["/files/0"]), "T"),
                    "set" => answer_set(&mut pane, answer),
                    _ => pane.get_ok(&en, "copy", paths(&["/files/0"]), "T"),
                }
                let sent = pane.asked.len() - asked;
                assert_eq!(sent, usize::from(reply == "get"), "{what}");
                // A retry here either waits for the read or names the copy, never the old cut.
                press(&mut pane);
                let named = |ask: &super::PasteAsk| match ask {
                    super::PasteAsk::Transfer { op, paths, .. } => {
                        op == "copy" && paths == &["/files/0"]
                    }
                    _ => false,
                };
                assert!(pane.asked.iter().all(named), "{what}: {:?}", pane.asked);
                if at == 0 && reply != "get" {
                    assert!(pane.asked.is_empty(), "{what}: nothing before the read");
                }
            }
            let what = format!("{answer:?} {order:?}");
            let asked = pane.asked.len();
            press(&mut pane);
            if answer == "T2" {
                // Another owner took the same files, before the publish or after it, so a read decides.
                assert!(pane.session.borrow().paste_waiting(1), "{what}");
                pane.get_ok(&en, "copy", paths(&["/files/0"]), "T");
            }
            assert_eq!(pane.asked.len(), asked + 1, "{what}: the watch is healthy");
            assert_eq!(pane.current().token, "T", "{what}");
            assert_eq!(pane.session.borrow().revision(), revision + 1, "{what}");
            assert_eq!(pane.session.borrow().pending_sets(), 0, "{what}");
        }
    }
}

#[test]
fn a_held_echo_keeps_the_selection_it_replaced_from_being_pasted_unread() {
    let en = english();
    for answer in ["T", "T2", ""] {
        let mut pane = Pane::new();
        pane.clip(&en, false, Some(paths(&["/files/0"])), vec![]);
        pane.changed("cut", paths(&["/old/a"]), "A");
        pane.changed("copy", paths(&["/files/0"]), "T");
        assert!(!pane.watch_failed());
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        assert_eq!(
            pane.sent.last().unwrap(),
            r#"{"c":"clipGet"}"#,
            "{answer:?}"
        );
        assert!(pane.asked.is_empty(), "{answer:?}: {:?}", pane.asked);
        answer_set(&mut pane, answer);
        pane.get_err(&en);
        assert_eq!(pane.pasted(), "copy:/files/0", "{answer:?}");
    }
    // The current copy still vouches for itself while its own echo is held.
    let mut pane = Pane::new();
    pane.clip(&en, false, Some(paths(&["/files/0"])), vec![]);
    pane.changed("copy", paths(&["/files/0"]), "T");
    pane.paste(&en, super::PendingPaste::transfer("/dest"));
    assert_eq!(pane.pasted(), "copy:/files/0");
}

#[test]
fn a_read_that_named_a_held_echo_loses_to_any_later_selection() {
    let en = english();
    for local in [false, true] {
        let mut pane = Pane::new();
        pane.clip(&en, false, Some(paths(&["/files/0"])), vec![]);
        pane.changed("cut", paths(&["/old/a"]), "A");
        pane.watch_error();
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        pane.changed("copy", paths(&["/files/0"]), "T");
        if local {
            pane.clip(&en, false, Some(paths(&["/newer/c"])), vec![]);
        } else {
            pane.changed("copy", paths(&["/newer/c"]), "C");
        }
        let held = pane.captured();
        pane.get_ok(&en, "copy", paths(&["/files/0"]), "T");
        assert_eq!(pane.captured(), held, "local: {local}");
        assert_eq!(pane.pasted(), "copy:/newer/c", "local: {local}");
    }
    // The token alone is not enough: the read's files and its intent must be the held ones too.
    for (clip, path) in [("cut", "/files/0"), ("copy", "/files/1")] {
        let mut pane = Pane::new();
        pane.clip(&en, false, Some(paths(&["/files/0"])), vec![]);
        pane.changed("cut", paths(&["/old/a"]), "A");
        pane.watch_error();
        pane.paste(&en, super::PendingPaste::transfer("/dest"));
        pane.changed("copy", paths(&["/files/0"]), "T");
        let held = pane.captured();
        pane.get_ok(&en, clip, paths(&[path]), "T");
        assert_eq!(pane.captured(), held, "{clip} {path}");
        assert!(!pane.session.borrow().reads_now(1), "{clip} {path}");
    }
}

#[test]
fn an_older_read_never_settles_a_held_echo_after_a_newer_one() {
    let en = english();
    let mut pane = Pane::new();
    let mut other = pane.fork();
    other.on(2);
    pane.clip(&en, false, Some(paths(&["/files/0"])), vec![]);
    pane.changed("cut", paths(&["/old/a"]), "A");
    pane.watch_error();
    other.watch_error();
    pane.paste(&en, super::PendingPaste::transfer("/dest"));
    other.paste(&en, super::PendingPaste::transfer("/dest"));
    other.get_ok(&en, "cut", paths(&["/other/b"]), "B");
    pane.changed("copy", paths(&["/files/0"]), "T");
    let held = pane.captured();
    pane.get_ok(&en, "copy", paths(&["/files/0"]), "T");
    assert_eq!(pane.captured(), held);
}

#[test]
fn displaced_copies_echo_in_the_order_they_were_made() {
    let en = english();
    let mut pane = Pane::new();
    pane.clip(&en, true, Some(paths(&["/files/0"])), vec![]);
    pane.clip(&en, false, Some(paths(&["/files/1"])), vec![]);
    pane.changed("cut", paths(&["/old/a"]), "A");
    answer_set(&mut pane, "own-0");
    answer_set(&mut pane, "own-1");
    pane.changed("cut", paths(&["/files/0"]), "own-0");
    assert_eq!(pane.current().token, "own-0");
    pane.changed("copy", paths(&["/files/1"]), "own-1");
    assert_eq!(pane.current().token, "own-1");
    // An older echo that a slower watcher names late never brings its cut back.
    let mut other = pane.fork();
    other.on(2);
    other.changed("cut", paths(&["/files/0"]), "own-0");
    assert_eq!(pane.current().token, "own-1");
    pane.paste(&en, super::PendingPaste::transfer("/dest"));
    assert!(pane.asked.is_empty(), "the watchers disagree");
    pane.get_ok(&en, "copy", paths(&["/files/1"]), "own-1");
    assert_eq!(pane.pasted(), "copy:/files/1");
    // The first watcher names the cut after the newer copy: offered again, which a read confirms.
    pane.changed("cut", paths(&["/files/0"]), "own-0");
    pane.paste(&en, super::PendingPaste::transfer("/dest"));
    pane.get_ok(&en, "cut", paths(&["/files/0"]), "own-0");
    assert_eq!(pane.pasted(), "move:/files/0");
}
