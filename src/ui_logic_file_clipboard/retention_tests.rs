//! Entry retention follows current selections, pending set replies and live paste captures.
use super::Session;
use crate::ui_logic_file_clipboard::harness::english;

#[test]
fn r4_copy_cycles_without_captures_do_not_keep_answered_history() {
    let en = english();
    let mut session = Session::new();
    let mut entries = Vec::new();
    for cycle in 0..1024 {
        session.set(7, vec!["/src/B".into()], false);
        entries.push(session.current_entry.weak());
        session.on_set(&en, 7, true, &format!("token{cycle}"), "");
        assert_eq!(entries.iter().filter(|entry| entry.strong_count() > 0).count(), 1);
    }
    session.foreign("none", Vec::new(), String::new());
    assert_eq!(session.pending_sets(), 0);
    assert!(!session.available());
    assert_eq!(entries.iter().filter(|entry| entry.strong_count() > 0).count(), 0,
        "no captures or pending replies can refer to any answered entry");

    session.set(7, vec!["/src/B".into()], true);
    let clip = session.current().clone();
    let first = session.capture();
    let second = session.capture();
    let held = first.weak();
    session.on_set(&en, 7, true, "captured", "");
    session.foreign("none", Vec::new(), String::new());
    assert_eq!(held.strong_count(), 2);
    let out = session.spent(&clip, &first, true);
    assert_eq!(out, vec![super::Out::Send(r#"{"c":"clipClear","token":"captured"}"#.into())]);
    drop(first);
    assert_eq!(held.strong_count(), 1, "the other capture still needs the answered token");
    assert_eq!(second.token(), "captured");
    drop(second);
    assert_eq!(held.strong_count(), 0, "cancelling the last capture releases the entry");

    for answer_first in [false, true] {
        session.set(7, vec!["/src/B".into()], false);
        let cancelled = session.capture();
        let held = cancelled.weak();
        session.foreign("none", Vec::new(), String::new());
        if answer_first {
            session.on_set(&en, 7, true, "cancelled", "");
        }
        drop(cancelled);
        assert_eq!(held.strong_count(), usize::from(!answer_first));
        if !answer_first {
            session.on_set(&en, 7, true, "cancelled", "");
        }
        assert_eq!(held.strong_count(), 0, "a late answer retains no abandoned copy history");
    }
}

#[test]
fn any_number_of_reports_keeps_one_slot_a_watcher_and_is_read_first() {
    let en = english();
    let mut session = Session::new();
    // Far more answered publishes than are kept, so the first ones are forgotten.
    for at in 0..1000 {
        session.set(1, vec![format!("/src/{at}")], true);
        session.on_set(&en, 1, true, &format!("own-{at}"), "");
        assert!(session.owned.len() <= 16);
    }
    assert_eq!(session.owned.len(), 16);
    session.set(1, vec!["/src/B".into()], false);
    for at in 0..50_000 {
        let watcher = at % 3 + 1;
        // Every report names something new, and a fifth of them files the window waits for.
        let mut path = format!("/other/{at}");
        if at % 5 == 4 {
            path = "/src/B".into();
        }
        session.on_changed(watcher, "copy", vec![path], format!("token-{at}"), "");
        assert!(session.views.len() <= 3, "one slot a watcher");
        assert!(!session.reads_now(1), "report {at} is checked first");
    }
    assert_eq!(session.views.len(), 3);
    // A forgotten publish named late is another owner's for all the window knows, so it is checked too.
    session.set(1, vec!["/src/C".into()], false);
    session.on_set(&en, 1, true, "newest", "");
    assert!(session.reads_now(1));
    session.on_changed(2, "cut", vec!["/src/0".into()], "own-0".into(), "");
    assert!(!session.reads_now(1));
}
