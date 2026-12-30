//! What this window reads, writes or sorts for itself never waits out a rest, however it meets a watched re-list.
use super::*;

#[gpui::test]
fn a_reload_out_of_sight_of_the_sizes_ends_the_rests(cx: &mut TestAppContext) {
    for (view, side, away) in [
        ("list", 0, View::Grid),
        // Pane 1 is hidden outside Dual.
        ("dual", 1, View::List),
    ] {
        let mut rig = Rig::rested(cx, view, side, 1);
        rig.view(away);
        rig.change();
        rig.land(1);
        rig.update(|shell, window, cx| shell.reload_folder(side, window, cx));
        rig.land(1);
        rig.asks();
        rig.view(if side == 1 { View::Dual } else { View::List });
        rig.walks("the reload asked for fresh sizes");
        rig.done();
    }
}

#[gpui::test]
fn a_search_over_a_watched_relist_ends_the_rests(cx: &mut TestAppContext) {
    let mut rig = Rig::rested(cx, "list", 0, 1);
    rig.change();
    rig.cx.simulate_keystrokes("/ x");
    rig.cx.simulate_keystrokes("escape escape");
    if rig.busy() {
        rig.land(1);
    }
    rig.asks();
    rig.update(|shell, window, cx| shell.reload_folder(0, window, cx));
    rig.land(1);
    rig.walks("the reload after the search asked for fresh sizes");
    rig.done();
}

// What this window asks for while the watched re-list is still out.
#[gpui::test]
fn this_windows_own_read_takes_over_a_watched_relist(cx: &mut TestAppContext) {
    for own in [
        Step::Fresh,
        Step::Reload,
        Step::Reread,
        Step::Refresh(None),
        Step::Open("/files".into()),
    ] {
        let mut rig = Rig::rested(cx, "list", 0, 1);
        rig.change();
        rig.step(own.clone());
        rig.land_all();
        rig.walks(&format!("{own:?}"));
        rig.done();
    }
    let mut rig = Rig::rested(cx, "list", 0, 1);
    rig.change();
    rig.receive(BackendEvent::Operations(DONE.into()));
    rig.land_all();
    rig.walks("a finished transfer");
    rig.done();
}

#[gpui::test]
fn this_windows_own_write_or_sort_walks_at_once(cx: &mut TestAppContext) {
    let mut rig = Rig::rested(cx, "list", 0, 1);
    rig.receive(BackendEvent::Operations(DONE.into()));
    rig.land(1);
    rig.walks("a finished transfer");
    rig.answer();
    // The write's own notice, its re-read held by a press on the rows until the release.
    let press = |held| {
        move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            shell.hold_pointer(0, held, window, cx)
        }
    };
    rig.receive(BackendEvent::Changed {
        path: "/files".into(),
    });
    rig.update(press(true));
    rig.receive(BackendEvent::Operations(DONE.into()));
    rig.wait(WATCH);
    assert!(!rig.busy(), "the press holds the re-read");
    rig.update(press(false));
    rig.wait(WATCH);
    rig.land(1);
    rig.walks("a held transfer");
    rig.answer();
    rig.step(Step::SortNext);
    let rows = folders(1, 1);
    rig.update(|shell, window, cx| landing(shell, 0, "/files", rows, window, cx));
    rig.walks("a sort");
    rig.done();
}

// A mark outside the held rows makes the watched re-list wait for its name first.
#[gpui::test]
fn a_reread_waiting_for_names_does_not_mark_the_next_listing(cx: &mut TestAppContext) {
    for own in [true, false] {
        let mut rig = Rig::rested(cx, "list", 0, 2000);
        rig.update(|shell, _, _| {
            let host = shell.panes[0].as_mut().unwrap();
            *host.selected = vec![1900];
            host.input.selection.sync(&host.selected);
        });
        rig.receive(BackendEvent::Changed {
            path: "/files".into(),
        });
        rig.wait(WATCH);
        assert!(!rig.busy(), "the names are asked first");
        if own {
            rig.step(Step::Reload);
            rig.receive(BackendEvent::Paths(vec!["/files/d1900".into()]));
        } else {
            rig.receive(BackendEvent::Paths(vec!["/files/d1900".into()]));
        }
        while !rig.busy() {
            rig.receive(BackendEvent::Paths(vec!["/files/d1900".into()]));
        }
        rig.land(1);
        if own {
            rig.walks("the reload dropped the watched re-read");
        } else {
            rig.rests("the names came back to the watched re-read");
        }
        rig.done();
    }
}

// The transfer ends while the watched re-read waits for names, and that one read pays for both.
#[gpui::test]
fn a_transfer_paid_by_a_waiting_watched_reread_walks_at_once(cx: &mut TestAppContext) {
    let mut rig = Rig::rested(cx, "list", 0, 2000);
    rig.update(|shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = vec![1900];
        host.input.selection.sync(&host.selected);
    });
    rig.receive(BackendEvent::Changed {
        path: "/files".into(),
    });
    rig.wait(WATCH);
    rig.receive(BackendEvent::Operations(DONE.into()));
    rig.receive(BackendEvent::Paths(vec!["/files/d1900".into()]));
    rig.land(1);
    rig.walks("the listing covers the finished transfer");
    rig.done();
}

// The Grid draws no sizes, so nothing sees the empty pane between the failure and the next listing.
#[gpui::test]
fn a_failed_watched_relist_leaves_no_rest(cx: &mut TestAppContext) {
    for (away, retried) in [(View::List, true), (View::Grid, true), (View::Grid, false)] {
        let mut rig = Rig::rested(cx, "list", 0, 1);
        rig.view(away);
        rig.change();
        rig.receive(BackendEvent::Refused {
            operation: "scan".into(),
            path: "/files".into(),
            message: "gone".into(),
            mode: 0,
        });
        assert!(!rig.busy());
        if retried {
            rig.update(|shell, window, cx| shell.reload_folder(0, window, cx));
        } else {
            rig.change();
        }
        rig.land(1);
        rig.update(|shell, _, cx| {
            shell.view = View::List;
            cx.notify();
        });
        rig.walks(&format!("{away:?}, retried by hand: {retried}"));
        rig.done();
    }
}

// Neither landing sees a frame between them, in either order.
#[gpui::test]
fn two_landings_in_one_frame_walk_when_either_is_this_windows(cx: &mut TestAppContext) {
    for watched_last in [false, true] {
        let mut rig = Rig::rested(cx, "list", 0, 1);
        rig.update(|shell, window, cx| {
            for watched in [!watched_last, watched_last] {
                if watched {
                    relist(shell, window, cx);
                } else {
                    let _ = shell.step(0, Step::Reload, window, cx);
                }
                landing(shell, 0, "/files", folders(1, 1), window, cx);
            }
        });
        rig.walks("one of them was a reload");
        rig.done();
    }
}

#[gpui::test]
fn a_write_or_undo_in_one_dual_pane_ends_the_other_panes_rests(cx: &mut TestAppContext) {
    let undo = r#"{"t":"undone","op":"move","ok":true}"#;
    for (event, changed_first, label) in [
        (BackendEvent::Operations(DONE.into()), false, "dual move"),
        (
            BackendEvent::Operations(DONE.into()),
            true,
            "dual move after watched landing",
        ),
        (
            BackendEvent::Producer(undo.into()),
            false,
            "dual undo of a move",
        ),
    ] {
        let mut rig = Rig::rested(cx, "dual", 0, 1);
        if changed_first {
            rig.change();
            rig.land(1);
            rig.rests(label);
            receive(&rig.shell, &mut rig.cx, 1, event);
            rig.cx.run_until_parked();
            assert_eq!(rig.asks(), 1, "{label}: wakes resting pane at once");
        } else {
            receive(&rig.shell, &mut rig.cx, 1, event);
            rig.change();
            rig.land(1);
            rig.walks(label);
        }
        rig.done();
    }
}
