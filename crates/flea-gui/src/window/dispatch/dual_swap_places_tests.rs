//! Recent, a rescoped search and a tag place list over another root; a swap sends and records the folder they opened over.
use super::*;
use crate::{
    backend::{Backend, Failure},
    navigation::folder_state::Order,
};
use flea::ui_logic_rail_places::recent::Visit;

pub(super) fn recent(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let visits = vec![Visit {
                path: "/tmp/alpha.txt".into(),
                stamp: "2026-12-01T00:00:00Z".into(),
            }];
            shell.recent_open(side, visits, window, cx);
        })
    });
}

// Both listings land, then each side's own Back returns to the folder it swapped away.
fn swaps(shell: &Entity<Shell>, cx: &mut VisualTestContext, from: [&str; 2]) {
    let [left, right] = from;
    lands(shell, cx, 0, right);
    lands(shell, cx, 1, left);
    assert_eq!(asked(shell, cx), [right, left]);
    assert!(!swapping(shell, cx));
    for (side, from) in [(0, left), (1, right)] {
        let last = back(shell, cx, side).last().cloned().unwrap();
        assert_eq!(last.path, from, "side {side} goes back to its own folder");
        step(shell, cx, side, Step::Back);
        assert_eq!(asked_on(shell, cx, side), from);
        lands(shell, cx, side, from);
    }
}

#[gpui::test]
fn a_real_recent_swaps_and_goes_back_to_the_folder_it_opened_over(cx: &mut TestAppContext) {
    for (side, other) in [(0, "/other"), (1, "/other"), (0, "/"), (1, "/")] {
        let mut from = [other; 2];
        from[side] = "/own";
        let (shell, cx) = dual(cx, "default", from, side);
        recent(&shell, cx, side);
        lands(&shell, cx, side, "/");
        assert_eq!(asked_on(&shell, cx, side), "/", "the history lists over /");
        cx.simulate_keystrokes(KEY);
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[side].as_ref().unwrap();
            assert_eq!(host.recent.on, side == 1, "it leaves with its own turn");
        });
        swaps(&shell, cx, from);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_recent_still_on_its_way_asks_for_the_root_it_swaps_to(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/own", "/"], 0);
    recent(&shell, cx, 0);
    sent();
    cx.simulate_keystrokes(KEY);
    assert_eq!(listed(), ["/"], "the history's own request is no folder");
    assert_eq!(asked_on(&shell, cx, 1), "/", "the right pane waits");
    swaps(&shell, cx, ["/own", "/"]);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_recent_that_cannot_open_the_root_keeps_the_right_pane_there(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/own", "/"], 0);
    recent(&shell, cx, 0);
    lands(&shell, cx, 0, "/");
    let history = back(&shell, cx, 0);
    shell.update(cx, |shell, _| {
        let (backend, _) = Backend::test_channel();
        shell.panes[0].as_mut().unwrap().backend = Some(backend);
    });
    cx.simulate_keystrokes(KEY);
    assert_eq!(asked(&shell, cx), ["/own", "/"], "no folder is in both");
    assert!(!swapping(&shell, cx));
    assert_eq!(back(&shell, cx, 0), history);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// Recent opened on the side still out is newer than the swap, so no late answer closes it.
#[gpui::test]
fn a_recent_opened_on_the_side_still_out_stays_open(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], side);
        let before = back(&shell, cx, 0);
        cx.simulate_keystrokes(KEY);
        if side == 1 {
            lands(&shell, cx, 0, "/right");
        }
        recent(&shell, cx, side);
        sent();
        lands(&shell, cx, side, "/");
        assert_eq!(listed(), Vec::<String>::new(), "side {side}: no restore");
        assert!(!swapping(&shell, cx));
        shell.read_with(cx, |shell, _| {
            assert!(shell.panes[side].as_ref().unwrap().recent.on);
        });
        // Closed, it gives back the folder that side stood on or had been given.
        step(&shell, cx, side, Step::Back);
        lands(&shell, cx, side, "/left");
        if side == 0 {
            assert_eq!(asked(&shell, cx), ["/left", "/right"]);
            assert_eq!(back(&shell, cx, 0), before);
        } else {
            assert_eq!(asked(&shell, cx), ["/right", "/left"]);
        }
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

// Opened and closed before any answer, Recent leaves nothing of the swap for a late one to carry on.
#[gpui::test]
fn a_recent_closed_before_its_first_answer_ends_the_swap(cx: &mut TestAppContext) {
    for waited in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let size = Order {
            key: "size",
            desc: true,
        };
        let order = |shell: &Shell| shell.panes[0].as_ref().unwrap().nav.order;
        let own = shell.read_with(cx, |shell, _| {
            let folders = &shell.panes[0].as_ref().unwrap().nav.folders;
            assert!(folders.borrow_mut().remember("/right", size).is_some());
            order(shell)
        });
        let (before, session) = (stacks(&shell, cx), saved(&shell, cx));
        cx.simulate_keystrokes(KEY);
        assert_eq!(shell.read_with(cx, |shell, _| order(shell)), size);
        if waited {
            shell.update(cx, |shell, cx| shell.show_waiting_place(0, cx));
        }
        recent(&shell, cx, 0);
        assert!(!swapping(&shell, cx), "the press ends it, not a reply");
        assert_eq!(stacks(&shell, cx), before);
        step(&shell, cx, 0, Step::Back);
        assert_eq!(asked(&shell, cx), ["/left", "/right"]);
        assert_eq!(shell.read_with(cx, |shell, _| order(shell)), own);
        sent();
        for path in ["/right", "/"] {
            late(&shell, cx, 0, path);
            assert_eq!(asked(&shell, cx), ["/left", "/right"], "after {path}");
        }
        lands(&shell, cx, 0, "/left");
        assert_eq!(listed(), Vec::<String>::new(), "the right pane never moves");
        assert_eq!(stacks(&shell, cx), before);
        assert_eq!(saved(&shell, cx), session);
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.panes[0].as_ref().unwrap().path, "/left");
        });
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

// The backend's answer to one sent request line, its number echoed as the backend echoes it.
fn answers(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str, listing: usize) {
    let request = flea::json::field_usize(line, "pickerGen").expect("a numbered request");
    let name = flea::json::field_str(line, "c").unwrap();
    let listed = r#"{"t":"listed","path":"/","n":1"#.to_owned();
    let rows = format!(
        r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{{"n":"{name}","d":false,"s":0,"m":0,"p":33188,"i":"file"}}]"#
    );
    for reply in [listed, rows] {
        let reply = format!(r#"{reply},"pickerGen":{request}}}"#);
        says(shell, cx, 0, Backend::test_reply_line(&reply));
    }
}

// Recent lists over "/" as well, so its late rows and the root's own answer name one path.
#[gpui::test]
fn a_recent_closed_over_the_root_before_its_answer_lists_the_root(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/", "/right"], 0);
    let shown = |shell: &Shell| {
        let host = shell.panes[0].as_ref().unwrap();
        let name = host.pane.held.row(0).map(|row| row.name.clone());
        (name, host.pane.busy(), host.nav.order)
    };
    let own = shell.read_with(cx, |shell, _| shown(shell).2);
    let (before, session) = (stacks(&shell, cx), saved(&shell, cx));
    cx.simulate_keystrokes(KEY);
    sent();
    recent(&shell, cx, 0);
    let history = sent().into_iter().find(|line| line.contains("listpaths"));
    step(&shell, cx, 0, Step::Back);
    let root = sent().into_iter().find(|line| line.contains("wantChanged"));
    let root = root.expect("Back lists the root at once");
    assert_eq!(flea::json::field_str(&root, "path").as_deref(), Some("/"));
    answers(&shell, cx, &history.unwrap(), 10);
    let (name, busy, _) = shell.read_with(cx, |shell, _| shown(shell));
    assert!(busy && name.as_deref() != Some("listpaths"), "{name:?}");
    answers(&shell, cx, &root, 11);
    let root = (Some("list".into()), false, own);
    assert_eq!(shell.read_with(cx, |shell, _| shown(shell)), root);
    assert_eq!(asked(&shell, cx), ["/", "/right"]);
    assert_eq!(listed(), Vec::<String>::new(), "the right pane never moves");
    assert_eq!((stacks(&shell, cx), saved(&shell, cx)), (before, session));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// The newest query's rows land over `root`, the scope's own folder.
pub(super) fn found(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, root: &str) {
    let r#gen = shell.read_with(cx, |shell, _| {
        let host = shell.panes[side].as_ref().unwrap();
        host.search.owner.session.r#gen as usize
    });
    let line = format!(
        r#"{{"t":"listed","path":"{}","n":1,"gen":{gen}}}"#,
        flea::json::escape(root)
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(side, Backend::test_reply_line(&line), window, cx);
            let reply = flea::protocol::Reply::Rows {
                start: 0,
                listing: 10 + r#gen,
                rows: vec![row("found", false)],
            };
            let generation = r#gen;
            shell.receive(side, Event::Session { generation, reply }, window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(asked_on(shell, cx, side), root, "results use their root");
}

#[gpui::test]
fn a_rescoped_search_and_a_tag_place_swap_the_folder_they_opened_over(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    for (side, tag) in [(0, false), (1, false), (0, true), (1, true)] {
        // The root itself on the other side is a different folder from the one searched from.
        for other in ["/other", root.as_str()] {
            let mut from = [other; 2];
            from[side] = "/own";
            let (shell, cx) = dual(cx, "default", from, side);
            if tag {
                cx.update(|window, cx| {
                    shell.update(cx, |shell, cx| shell.search_tag(side, "work", window, cx))
                });
            } else {
                cx.simulate_keystrokes("f tab n");
            }
            found(&shell, cx, side, &root);
            cx.update(|window, cx| shell.update(cx, |shell, cx| shell.swap_panes(window, cx)));
            swaps(&shell, cx, from);
            shell.update(cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

#[gpui::test]
fn a_tag_place_opened_on_the_side_still_out_stays_open(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    for (side, to) in [(0, "/right"), (1, "/left")] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], side);
        let session = saved(&shell, cx);
        cx.simulate_keystrokes(KEY);
        if side == 1 {
            lands(&shell, cx, 0, "/right");
        }
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.search_tag(side, "work", window, cx))
        });
        sent();
        // The folder asked for before the tag still answers first, and is no longer waited for.
        late(&shell, cx, side, to);
        assert!(!swapping(&shell, cx));
        if side == 0 {
            assert_eq!(saved(&shell, cx), session, "both panes draw /right");
        }
        found(&shell, cx, side, &root);
        assert_eq!(listed(), Vec::<String>::new(), "side {side}: no restore");
        assert_eq!(asked_on(&shell, cx, 1 - side), "/right");
        shell.read_with(cx, |shell, _| {
            let search = &shell.panes[side].as_ref().unwrap().search.owner;
            assert!(search.active() && !search.session.leaving);
        });
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

fn refused(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, path: &str) {
    let event = Event::Refused {
        operation: "scan".into(),
        path: path.into(),
        message: "No such file or directory".into(),
        mode: 0,
    };
    says(shell, cx, side, event);
}

fn tag(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.search_tag(side, "work", window, cx))
    });
    sent();
}

fn searches(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> bool {
    shell.read_with(cx, |shell, _| {
        let search = &shell.panes[side].as_ref().unwrap().search.owner;
        search.active() && !search.session.leaving
    })
}

// The refusal answers the folder the swap asked for, never the tag place opened after it.
#[gpui::test]
fn a_swap_folder_refused_under_a_newer_tag_place_never_closes_it(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    for (side, waited) in [(0, false), (1, false), (0, true), (1, true)] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], side);
        let before = stacks(&shell, cx);
        cx.simulate_keystrokes(KEY);
        if side == 1 {
            lands(&shell, cx, 0, "/right");
        }
        let to = asked_on(&shell, cx, side);
        if waited {
            shell.update(cx, |shell, cx| shell.show_waiting_place(side, cx));
        }
        tag(&shell, cx, side);
        refused(&shell, cx, side, &to);
        assert!(searches(&shell, cx, side), "side {side}: it stays open");
        assert!(!swapping(&shell, cx));
        found(&shell, cx, side, &root);
        assert!(searches(&shell, cx, side));
        assert_eq!(listed(), Vec::<String>::new(), "side {side}: no restore");
        shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[side].as_ref().unwrap().pane;
            assert_eq!(pane.held.row(0).unwrap().name, "found");
        });
        // Closed, it gives back the folder that side stood on or had been given, as Recent does.
        step(&shell, cx, side, Step::Back);
        lands(&shell, cx, side, "/left");
        if side == 0 {
            assert_eq!(asked(&shell, cx), ["/left", "/right"]);
            assert_eq!(stacks(&shell, cx), before);
        } else {
            assert_eq!(asked(&shell, cx), ["/right", "/left"]);
        }
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_folder_refused_on_its_way_back_never_closes_a_newer_tag_place(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = stacks(&shell, cx);
    cx.simulate_keystrokes(KEY);
    refuses(&shell, cx, 0);
    assert_eq!(asked(&shell, cx), ["/left", "/right"], "it goes back");
    tag(&shell, cx, 0);
    refused(&shell, cx, 0, "/left");
    assert!(searches(&shell, cx, 0));
    found(&shell, cx, 0, &root);
    assert!(searches(&shell, cx, 0));
    step(&shell, cx, 0, Step::Back);
    assert_eq!(asked(&shell, cx), ["/left", "/right"]);
    assert_eq!(stacks(&shell, cx), before);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// A dying backend closes its pane's search, which is no choice of the user's either.
#[gpui::test]
fn a_right_backend_that_dies_under_a_tag_place_gives_the_left_folder_back(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    for newer in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = stacks(&shell, cx);
        if newer {
            cx.simulate_keystrokes(KEY);
        }
        tag(&shell, cx, 1);
        found(&shell, cx, 1, &root);
        if !newer {
            cx.simulate_keystrokes(KEY);
        }
        assert_eq!(asked_on(&shell, cx, 0), "/right");
        let failure = Failure {
            key: "window.backend_reader",
            detail: "fixture EOF".into(),
        };
        says(&shell, cx, 1, Event::Failed(failure));
        assert_eq!(asked_on(&shell, cx, 0), "/left");
        says(&shell, cx, 1, Event::Drained);
        late(&shell, cx, 0, "/right");
        lands(&shell, cx, 0, "/left");
        assert!(!swapping(&shell, cx));
        assert_eq!(stacks(&shell, cx), before);
        shell.update(cx, |shell, _| {
            let right = shell.panes[1].as_ref().unwrap();
            assert!(right.stopped && right.restarts.is_empty());
            shell.stop_for_app_quit()
        });
    }
}
