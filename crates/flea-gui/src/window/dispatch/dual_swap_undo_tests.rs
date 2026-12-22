//! A swap one side cannot finish puts both panes back, with their histories, and never leaves one folder in both.
use super::*;
use crate::backend::{Backend, Event, Failure};

fn denies(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, message: &str) {
    let event = Event::Refused {
        operation: "scan".into(),
        path: asked_on(shell, cx, side),
        message: message.into(),
        mode: 0,
    };
    says(shell, cx, side, event);
}

fn fails(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    let failure = Failure {
        key: "window.backend_reader",
        detail: "fixture EOF".into(),
    };
    says(shell, cx, side, Event::Failed(failure));
}

fn dies(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    fails(shell, cx, side);
    says(shell, cx, side, Event::Drained);
}

// A backend nothing reads any more, which only the next request finds out.
fn unheard(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    shell.update(cx, |shell, _| {
        let (backend, _) = Backend::test_channel();
        shell.panes[side].as_mut().unwrap().backend = Some(backend);
    });
}

fn histories(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [Vec<Entry>; 2] {
    [0, 1].map(|side| back(shell, cx, side))
}

// Both panes list and draw their own folders again, the cursor row included.
fn restored(shell: &Entity<Shell>, cx: &mut VisualTestContext, before: &[Vec<Entry>; 2]) {
    assert!(!swapping(shell, cx));
    assert_eq!(asked(shell, cx), ["/left", "/right"]);
    for (side, path) in [(0, "/left"), (1, "/right")] {
        let out = shell.read_with(cx, |shell, _| {
            shell.panes[side].as_ref().unwrap().pane.busy()
        });
        if out {
            lands(shell, cx, side, path);
        }
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[side].as_ref().unwrap();
            assert_eq!(host.path, path);
            assert_eq!(host.pane.state.kind, crate::pane::Kind::Ready);
            assert!(!host.stopped);
        });
    }
    assert_eq!(&histories(shell, cx), before);
}

#[gpui::test]
fn a_left_folder_that_cannot_open_never_moves_the_right_pane(cx: &mut TestAppContext) {
    for message in ["No such file or directory", "Permission denied"] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = histories(&shell, cx);
        cx.simulate_keystrokes(KEY);
        denies(&shell, cx, 0, message);
        assert_eq!(listed(), ["/right", "/left"], "only the left pane asked");
        restored(&shell, cx, &before);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_left_backend_that_dies_never_moves_the_right_pane(cx: &mut TestAppContext) {
    for sent_first in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = histories(&shell, cx);
        if !sent_first {
            unheard(&shell, cx, 0);
        }
        cx.simulate_keystrokes(KEY);
        if sent_first {
            dies(&shell, cx, 0);
        }
        restored(&shell, cx, &before);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_right_folder_that_cannot_open_gives_both_folders_back(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 1);
    let before = histories(&shell, cx);
    cx.simulate_keystrokes(KEY);
    lands(&shell, cx, 0, "/right");
    refuses(&shell, cx, 1);
    restored(&shell, cx, &before);
    focused_on(&shell, cx, 1);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_right_backend_that_dies_gives_both_folders_back(cx: &mut TestAppContext) {
    for sent_first in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = histories(&shell, cx);
        if !sent_first {
            unheard(&shell, cx, 1);
        }
        cx.simulate_keystrokes(KEY);
        lands(&shell, cx, 0, "/right");
        if sent_first {
            assert_eq!(asked(&shell, cx), ["/right", "/left"]);
            dies(&shell, cx, 1);
        }
        restored(&shell, cx, &before);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

// The left pane landed, so only the right one is still out when the left backend ends.
#[gpui::test]
fn a_left_backend_that_dies_after_it_landed_gives_both_folders_back(cx: &mut TestAppContext) {
    for right_first in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = histories(&shell, cx);
        let session = saved(&shell, cx);
        cx.simulate_keystrokes(KEY);
        lands(&shell, cx, 0, "/right");
        fails(&shell, cx, 0);
        if right_first {
            lands(&shell, cx, 1, "/left");
            assert!(swapping(&shell, cx), "half a pair is not a swap");
        }
        says(&shell, cx, 0, Event::Drained);
        assert_eq!(asked(&shell, cx), ["/left", "/right"]);
        let late = flea::protocol::Reply::Listed {
            path: "/left".into(),
            total: 1,
        };
        says(&shell, cx, 1, Event::Reply(late));
        assert_eq!(saved(&shell, cx), session);
        restored(&shell, cx, &before);
        assert_eq!(saved(&shell, cx), session);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_right_backend_that_dies_before_its_turn_is_not_restarted(cx: &mut TestAppContext) {
    for drained in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = histories(&shell, cx);
        let session = saved(&shell, cx);
        cx.simulate_keystrokes(KEY);
        fails(&shell, cx, 1);
        if drained {
            says(&shell, cx, 1, Event::Drained);
        }
        assert_eq!(asked(&shell, cx), ["/left", "/right"]);
        lands(&shell, cx, 0, "/left");
        if !drained {
            says(&shell, cx, 1, Event::Drained);
        }
        assert_eq!(histories(&shell, cx), before);
        assert_eq!(saved(&shell, cx), session);
        shell.read_with(cx, |shell, _| {
            let right = shell.panes[1].as_ref().unwrap();
            assert!(right.stopped && right.restarts.is_empty());
        });
        step(&shell, cx, 1, Step::Retry);
        restored(&shell, cx, &before);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

// The folder the right pane still waited for at the key ends with its backend, which is no choice of the user's.
#[gpui::test]
fn a_right_backend_that_dies_with_its_folder_still_out_gives_the_left_one_back(
    cx: &mut TestAppContext,
) {
    for opens in [true, false] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        for (side, own) in [(0, "/left"), (1, "/right")] {
            step(&shell, cx, side, Step::Open("/deep".into()));
            lands(&shell, cx, side, "/deep");
            step(&shell, cx, side, Step::Back);
            lands(&shell, cx, side, own);
        }
        // An open drops the right pane's Forward stack, and a Back adds to it.
        let out = if opens {
            Step::Open("/next".into())
        } else {
            Step::Back
        };
        step(&shell, cx, 1, out);
        let out = asked_on(&shell, cx, 1);
        let before = stacks(&shell, cx);
        assert_eq!(before[0].forward, [Entry::new("/deep", "a", 0)]);
        assert_eq!(before[1].forward.len(), if opens { 0 } else { 2 });
        let session = saved(&shell, cx);
        cx.simulate_keystrokes(KEY);
        assert_eq!(asked(&shell, cx), [out.clone(), out.clone()]);
        fails(&shell, cx, 1);
        assert_eq!(asked_on(&shell, cx, 0), "/left", "at once, not on a reply");
        assert_eq!(stacks(&shell, cx), before);
        says(&shell, cx, 1, Event::Drained);
        late(&shell, cx, 0, &out);
        assert_eq!(asked_on(&shell, cx, 0), "/left", "the late folder is old");
        lands(&shell, cx, 0, "/left");
        assert!(!swapping(&shell, cx));
        assert_eq!(stacks(&shell, cx), before);
        assert_eq!(saved(&shell, cx), session);
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.panes[0].as_ref().unwrap().path, "/left");
            let right = shell.panes[1].as_ref().unwrap();
            assert!(right.stopped && right.restarts.is_empty());
            assert_eq!(right.pane.state.target, out, "what a reload opens");
        });
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

// The right pane swaps the folder it asked for at the key, so that folder's refusal does not leave half a swap.
#[gpui::test]
fn a_right_folder_refused_before_its_turn_still_swaps(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    step(&shell, cx, 1, Step::Open("/next".into()));
    cx.simulate_keystrokes(KEY);
    refuses(&shell, cx, 1);
    assert!(swapping(&shell, cx));
    assert_eq!(asked_on(&shell, cx, 0), "/next");
    lands(&shell, cx, 0, "/next");
    assert_eq!(asked(&shell, cx), ["/next", "/left"]);
    lands(&shell, cx, 1, "/left");
    assert!(!swapping(&shell, cx));
    assert_eq!(back(&shell, cx, 1).last().unwrap().path, "/next");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_backend_that_failed_and_has_not_drained_takes_no_swap(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = histories(&shell, cx);
        fails(&shell, cx, side);
        sent();
        cx.simulate_keystrokes(KEY);
        assert_eq!(listed(), Vec::<String>::new(), "side {side} is ending");
        assert!(!swapping(&shell, cx));
        assert_eq!(asked(&shell, cx), ["/left", "/right"]);
        assert_eq!(histories(&shell, cx), before);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_right_pane_that_cannot_restart_reloads_its_own_folder(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    cx.simulate_keystrokes(KEY);
    lands(&shell, cx, 0, "/right");
    shell.update(cx, |shell, _| {
        let host = shell.panes[1].as_mut().unwrap();
        host.restarts.extend([std::time::Instant::now(); 3]);
    });
    dies(&shell, cx, 1);
    lands(&shell, cx, 0, "/left");
    assert_eq!(asked(&shell, cx), ["/left", "/right"]);
    shell.update(cx, |shell, _| {
        shell.panes[1].as_mut().unwrap().restarts.clear()
    });
    step(&shell, cx, 1, Step::Retry);
    assert_eq!(
        asked(&shell, cx),
        ["/left", "/right"],
        "not the left folder"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_pane_that_cannot_navigate_keeps_both_still(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        shell.update(cx, |shell, _| {
            shell.panes[side].as_mut().unwrap().stopped = true
        });
        cx.simulate_keystrokes(KEY);
        assert_eq!(listed(), Vec::<String>::new(), "side {side} has no backend");
        shell.update(cx, |shell, cx| {
            shell.panes[side].as_mut().unwrap().stopped = false;
            let trash = shell.trash.as_mut().expect("mounted Trash");
            trash.side = side;
            trash.pane.update(cx, |pane, _| {
                pane.host.view.opened = true;
                pane.host.view.confirming = true;
            });
        });
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.swap_panes(window, cx)));
        assert_eq!(listed(), Vec::<String>::new(), "side {side} waits on Trash");
        assert_eq!(asked(&shell, cx), ["/left", "/right"]);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn the_saved_session_never_names_one_folder_twice(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = saved(&shell, cx);
    cx.simulate_keystrokes(KEY);
    lands(&shell, cx, 0, "/right");
    assert_eq!(saved(&shell, cx), before, "a half swap is not written");
    lands(&shell, cx, 1, "/left");
    assert!(saved(&shell, cx).contains(r#""paths":["/right","/left"]"#));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn the_saved_session_waits_for_both_folders_to_come_back(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = saved(&shell, cx);
    cx.simulate_keystrokes(KEY);
    lands(&shell, cx, 0, "/right");
    refuses(&shell, cx, 1);
    shell.update(cx, |shell, cx| shell.focus_pane(1, cx));
    assert_eq!(saved(&shell, cx), before, "both panes still draw /right");
    lands(&shell, cx, 1, "/right");
    assert_eq!(saved(&shell, cx), before, "the left one is still out");
    lands(&shell, cx, 0, "/left");
    let after = saved(&shell, cx);
    assert!(after.contains(r#""paths":["/left","/right"]"#));
    assert!(after.contains(r#""focus":1"#), "the focus follows the pair");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_left_folder_refused_after_it_waited_is_never_saved(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = saved(&shell, cx);
    cx.simulate_keystrokes(KEY);
    shell.update(cx, |shell, cx| shell.show_waiting_place(0, cx));
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().path, "/right");
    });
    refuses(&shell, cx, 0);
    assert_eq!(asked(&shell, cx), ["/left", "/right"]);
    assert_eq!(saved(&shell, cx), before);
    // The folder it came from is gone as well.
    refuses(&shell, cx, 0);
    assert_eq!(saved(&shell, cx), before);
    step(&shell, cx, 0, Step::Open("/next".into()));
    lands(&shell, cx, 0, "/next");
    assert!(saved(&shell, cx).contains(r#""paths":["/next","/right"]"#));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_trash_opened_meanwhile_stays_open_when_the_left_folder_fails(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = histories(&shell, cx);
    cx.simulate_keystrokes(KEY);
    shell.update(cx, |shell, cx| {
        let trash = shell.trash.as_mut().expect("mounted Trash");
        trash.side = 0;
        trash
            .pane
            .update(cx, |pane, _| pane.host.view.opened = true);
    });
    refuses(&shell, cx, 0);
    shell.read_with(cx, |shell, cx| {
        let trash = shell.trash.as_ref().unwrap();
        assert!(trash.pane.read(cx).view().opened);
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.state.target, "/left", "what a reload opens");
    });
    assert_eq!(histories(&shell, cx), before);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
