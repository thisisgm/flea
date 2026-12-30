//! Leaving Dual lets the right pane go after its grace, never with work out, and Dual brings it back as it stood.
use super::retire::GRACE;
use crate::{
    backend::{Backend, Closing, Event},
    g2::file_clipboard::carry::Carrying,
    navigation::{folder_state::Order, history::Entry, Listing},
    state::{
        constructor_fixture::{isolated_services, Services},
        tests::shell_with,
        Shell,
    },
    window::{pane::PaneHost, startup::View},
};
use flea::protocol::{Reply, RowFacts};
use gpui::{AppContext, Context, Entity, TestAppContext, VisualTestContext, Window};
use std::{cell::RefCell, rc::Rc, time::Duration};

thread_local! {
    static ASKED: RefCell<Vec<Listing>> = const { RefCell::new(Vec::new()) };
}

fn rows() -> Vec<RowFacts> {
    (0..200)
        .map(|at| RowFacts {
            name: format!("row-{at:03}"),
            ..Default::default()
        })
        .collect()
}

pub(super) fn list(
    shell: &mut Shell,
    listing: usize,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    for reply in [
        Reply::Listed {
            path: "/right".into(),
            total: 200,
        },
        Reply::Rows {
            start: 0,
            rows: rows(),
            listing,
        },
    ] {
        shell.receive(1, Event::Reply(reply), window, cx);
    }
}

pub(super) type Rig = (Entity<Shell>, Box<dyn Fn() -> Closing>, VisualTestContext);

/// A window in Dual with 200 rows listed on the right.
pub(super) fn dual(cx: &mut TestAppContext) -> Rig {
    ASKED.take();
    cx.update(|cx| {
        isolated_services(cx);
        cx.global_mut::<Services>().backend = |listing, cx| {
            ASKED.with_borrow_mut(|asked| asked.push(listing.clone()));
            let (backend, requests) = Backend::test_channel();
            cx.on_release(move |_, _| drop(requests)).detach();
            Ok(backend)
        };
    });
    let (left, _) = Backend::test_channel();
    let (right, requests) = Backend::test_channel();
    let closing = Box::new(right.closing_probe());
    let mut window = cx.add_empty_window();
    let shell = window.update(|window, cx| {
        let entity = cx.new(|cx| {
            cx.on_release(move |_, _| drop(requests)).detach();
            shell_with(left, cx)
        });
        entity.update(cx, |shell, cx| {
            let mut host = PaneHost::new("/right".into(), None, 620., &shell.locale);
            host.pane.use_executor(cx.background_executor().clone());
            host.backend = Some(right);
            shell.panes[1] = Some(host);
            assert!(shell.lifecycle.attach(1));
            shell.set_view(View::Dual, window, cx);
            list(shell, 2, window, cx);
            assert_eq!(shell.view, View::Dual);
        });
        entity
    });
    window.run_until_parked();
    (shell, closing, window)
}

pub(super) fn view(shell: &Entity<Shell>, view: View, window: &mut VisualTestContext) {
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_view(view, window, cx));
    });
    window.run_until_parked();
}

pub(super) fn pass(time: Duration, window: &mut VisualTestContext) {
    window.advance_clock(time);
    window.run_until_parked();
}

pub(super) fn kept(shell: &Entity<Shell>, window: &mut VisualTestContext) -> bool {
    window.read(|cx| shell.read(cx).panes[1].is_some())
}

fn idle(shell: &Entity<Shell>, window: &mut VisualTestContext) -> bool {
    window.read(|cx| shell.read(cx).dual_focus.retire.idle())
}

const NEARLY: Duration = GRACE.saturating_sub(Duration::from_millis(1));

#[gpui::test]
fn leaving_dual_retires_the_right_pane_after_its_grace(cx: &mut TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    let trims = crate::heap_trim::calls();
    view(&shell, View::List, &mut window);
    // Another single view keeps the grace that is running, and never starts it over.
    pass(NEARLY, &mut window);
    view(&shell, View::Columns, &mut window);
    assert!(kept(&shell, &mut window), "the grace has not run out");
    assert_eq!(closing(), Closing::Open);
    pass(Duration::from_millis(1), &mut window);
    assert!(!kept(&shell, &mut window), "the hidden pane is gone");
    assert!(matches!(closing(), Closing::Quit(_)), "its child was quit");
    assert!(crate::heap_trim::calls() > trims, "its heap went back");
    assert!(idle(&shell, &mut window), "nothing is left to wake for");
    window.read(|cx| {
        let shell = shell.read(cx);
        assert_eq!(shell.view, View::Columns);
        assert_eq!(shell.lifecycle.live_count(), 1);
        assert!(shell.panes[0].as_ref().unwrap().backend.is_some());
    });
    // The one child left is the only one a closing window waits for.
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(!shell.close(window, cx));
            shell.lifecycle.drained(0);
            assert_eq!(
                shell.lifecycle.phase(),
                crate::window::lifecycle::Phase::Closed
            );
        });
    });
}

#[gpui::test]
fn returning_to_dual_inside_the_grace_keeps_the_pane_warm(cx: &mut TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    let held = |window: &mut VisualTestContext| {
        window.read(|cx| Rc::clone(&shell.read(cx).panes[1].as_ref().unwrap().pane.held))
    };
    let before = held(&mut window);
    view(&shell, View::List, &mut window);
    pass(NEARLY, &mut window);
    view(&shell, View::Dual, &mut window);
    assert!(
        idle(&shell, &mut window),
        "the pending retirement was cancelled"
    );
    pass(GRACE * 4, &mut window);
    assert!(
        Rc::ptr_eq(&before, &held(&mut window)),
        "the same rows stand"
    );
    assert_eq!(closing(), Closing::Open);
    ASKED.with_borrow(|asked| assert!(asked.is_empty(), "no second backend was started"));
}

#[gpui::test]
fn dual_after_retirement_rebuilds_the_pane_as_it_stood(cx: &mut TestAppContext) {
    let (shell, _, mut window) = dual(cx);
    let order = Order {
        key: "size",
        desc: true,
    };
    let scroll = window.update(|_, cx| {
        shell.update(cx, |shell, _| {
            let host = shell.panes[1].as_mut().unwrap();
            host.nav.order = order;
            host.nav.history.back.push(Entry::new("/before", "a", 4));
            host.pane.cursor = 120;
            host.pane.reveal_cursor();
            *host.selected = vec![7, 120];
            shell.dual_focus.last_side = 1;
            shell.panes[1].as_ref().unwrap().pane.scroll_y
        })
    });
    assert!(scroll > 0.);
    view(&shell, View::List, &mut window);
    pass(GRACE, &mut window);
    assert!(!kept(&shell, &mut window));

    view(&shell, View::Dual, &mut window);
    assert!(kept(&shell, &mut window), "Dual starts the pane again");
    ASKED.with_borrow(|asked| {
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].path, "/right");
        assert_eq!(asked[0].order, order);
        assert_eq!(asked[0].select.as_deref(), Some("/right/row-120"));
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            list(shell, 1, window, cx);
            assert_eq!(shell.view, View::Dual);
            assert_eq!(shell.focus_side, 1);
            let host = shell.panes[1].as_ref().unwrap();
            assert_eq!(host.path, "/right");
            assert_eq!(host.pane.cursor, 120);
            assert_eq!(*host.selected, [7, 120]);
            assert_eq!(host.pane.scroll_y, scroll);
            assert_eq!(host.nav.order, order);
            assert!(!host.nav.preserve_sort);
            assert_eq!(
                host.nav.history.back,
                [Entry::new("/before", "a", 4)],
                "Back still leaves the folder"
            );
        });
    });
}

#[gpui::test]
fn a_lone_mark_comes_back_lone(cx: &mut TestAppContext) {
    let (shell, _, mut window) = dual(cx);
    window.update(|_, cx| {
        shell.update(cx, |shell, _| {
            let host = shell.panes[1].as_mut().unwrap();
            host.pane.cursor = 9;
            host.input.selection.only(&mut host.selected, 9);
        });
    });
    view(&shell, View::List, &mut window);
    pass(GRACE, &mut window);
    view(&shell, View::Dual, &mut window);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            list(shell, 1, window, cx);
            let host = shell.panes[1].as_ref().unwrap();
            assert_eq!(*host.selected, [9]);
            assert!(host.input.selection.is_lone(), "a plain move carries it");
        });
    });
}

#[gpui::test]
fn a_running_copy_defers_retirement_until_it_ends(cx: &mut TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    let backend = |window: &mut VisualTestContext, act: &dyn Fn(&Backend)| {
        window.update(|_, cx| {
            shell.update(cx, |shell, cx| {
                act(shell.panes[1].as_ref().unwrap().backend.as_ref().unwrap());
                // The reader hands the window every reply after its thread has read it.
                cx.notify();
            })
        });
        window.run_until_parked();
    };
    let copy = r#"{"c":"transfer","op":"copy","paths":["/right/a"],"dest":"/left"}"#;
    backend(&mut window, &|backend| backend.line(copy.into()).unwrap());
    backend(&mut window, &|backend| {
        backend.test_answered(r#"{"t":"transferstarted","id":12,"n":1,"moving":false}"#)
    });
    view(&shell, View::List, &mut window);
    pass(GRACE * 10, &mut window);
    assert!(kept(&shell, &mut window), "a copy is never cut off");
    assert_eq!(closing(), Closing::Open);
    window.read(|cx| {
        let retire = &shell.read(cx).dual_focus.retire;
        assert!(retire.waits_without_a_timer(), "waiting costs no wakeups");
    });

    backend(&mut window, &|backend| {
        backend.test_answered(r#"{"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0}"#)
    });
    assert!(
        kept(&shell, &mut window),
        "its result has the grace to be read"
    );
    pass(GRACE, &mut window);
    assert!(!kept(&shell, &mut window), "then the pane goes");
    assert!(matches!(closing(), Closing::Quit(_)));
    assert!(idle(&shell, &mut window));
}

#[gpui::test]
fn dual_during_a_deferred_retirement_keeps_the_pane(cx: &mut TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    window.update(|_, cx| {
        shell.update(cx, |shell, _| {
            let backend = shell.panes[1].as_ref().unwrap().backend.as_ref().unwrap();
            let trash = r#"{"c":"trash","paths":["/right/a"]}"#;
            backend.line(trash.into()).unwrap();
        });
    });
    view(&shell, View::Grid, &mut window);
    pass(GRACE, &mut window);
    assert!(kept(&shell, &mut window) && !idle(&shell, &mut window));
    view(&shell, View::Dual, &mut window);
    window.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let backend = shell.panes[1].as_ref().unwrap().backend.as_ref().unwrap();
            backend.test_answered(r#"{"t":"trashed","id":1,"ok":1,"failed":0,"moved":[]}"#);
            cx.notify();
        });
    });
    pass(GRACE * 4, &mut window);
    assert!(kept(&shell, &mut window) && idle(&shell, &mut window));
    assert_eq!(closing(), Closing::Open);
}

#[gpui::test]
fn marks_past_the_held_rows_and_open_cards_keep_the_pane(cx: &mut TestAppContext) {
    let (shell, _, mut window) = dual(cx);
    let set = |window: &mut VisualTestContext, act: &dyn Fn(&mut Shell)| {
        window.update(|_, cx| {
            shell.update(cx, |shell, cx| {
                act(shell);
                cx.notify();
            })
        });
    };
    set(&mut window, &|shell| {
        *shell.panes[1].as_mut().unwrap().selected = vec![5_000];
    });
    view(&shell, View::List, &mut window);
    pass(GRACE, &mut window);
    assert!(
        kept(&shell, &mut window),
        "an unnamed mark cannot be found again"
    );
    set(&mut window, &|shell| {
        shell.panes[1].as_mut().unwrap().selected.clear();
        shell.rename.sent[1] = true;
    });
    pass(GRACE, &mut window);
    assert!(kept(&shell, &mut window), "a rename's answer is still out");
    set(&mut window, &|shell| shell.rename.sent[1] = false);
    pass(GRACE, &mut window);
    assert!(!kept(&shell, &mut window));
}

#[gpui::test]
fn rows_carried_from_the_right_pane_keep_it_until_they_are_dropped(cx: &mut TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.focus_side = 1;
            assert!(shell.carry_lift(window, cx));
            let paths = vec!["/right/row-000".into()];
            shell.receive(1, Event::Paths(paths), window, cx);
        });
    });
    let carried = |window: &mut VisualTestContext| {
        window.read(|cx| cx.global::<Carrying>().carry.riding().is_some())
    };
    assert!(carried(&mut window));
    view(&shell, View::List, &mut window);
    pass(GRACE * 4, &mut window);
    assert!(
        kept(&shell, &mut window) && carried(&mut window),
        "the carry still rides"
    );
    // It can end in another window, which never notifies this one.
    window.update(|_, cx| cx.global_mut::<Carrying>().carry.cancel());
    window.run_until_parked();
    pass(GRACE, &mut window);
    assert!(
        !kept(&shell, &mut window),
        "a dropped carry lets the pane go"
    );
    assert!(matches!(closing(), Closing::Quit(_)));
}
