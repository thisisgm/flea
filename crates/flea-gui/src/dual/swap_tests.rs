//! Swap panes around retirement: a hidden or missing right pane is left alone, and a rebuilt one swaps like any other.
use super::{
    retire::GRACE,
    retire_tests::{dual, kept, list, pass, view},
};
use crate::{
    backend::{Backend, Event},
    state::Shell,
    window::startup::View,
};
use flea::protocol::Reply;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

// The retirement rig, whose own left pane has no backend listening, with one that does.
fn answered(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, _, mut window) = dual(cx);
    window.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let (left, requests) = Backend::test_channel();
            cx.on_release(move |_, _| drop(requests)).detach();
            shell.panes[0].as_mut().unwrap().backend = Some(left);
        })
    });
    (shell, window)
}

fn swap(shell: &Entity<Shell>, window: &mut VisualTestContext) {
    window.update(|window, cx| shell.update(cx, |shell, cx| shell.swap_panes(window, cx)));
    window.run_until_parked();
}

// The folder `side` asked for answers empty.
fn lands(shell: &Entity<Shell>, window: &mut VisualTestContext, side: usize, path: &str) {
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            for reply in [
                Reply::Listed {
                    path: path.into(),
                    total: 0,
                },
                Reply::Rows {
                    start: 0,
                    rows: Vec::new(),
                    listing: 9,
                },
            ] {
                shell.receive(side, Event::Reply(reply), window, cx);
            }
        })
    });
    pass(Duration::from_secs(1), window);
}

fn place(shell: &Entity<Shell>, window: &mut VisualTestContext, side: usize) -> Option<String> {
    window.read(|cx| {
        let host = shell.read(cx).panes[side].as_ref()?;
        Some(host.pane.place().to_owned())
    })
}

#[gpui::test]
fn a_hidden_retired_or_pending_right_pane_is_not_swapped(cx: &mut TestAppContext) {
    let (shell, mut window) = answered(cx);
    let left = place(&shell, &mut window, 0);
    view(&shell, View::List, &mut window);
    swap(&shell, &mut window);
    assert_eq!(
        place(&shell, &mut window, 0),
        left,
        "hidden inside its grace"
    );
    pass(GRACE, &mut window);
    assert!(
        !kept(&shell, &mut window),
        "the swap did not extend the grace"
    );
    swap(&shell, &mut window);
    assert_eq!(place(&shell, &mut window, 0), left, "retired");
    view(&shell, View::Dual, &mut window);
    window.read(|cx| assert!(shell.read(cx).dual_pending));
    swap(&shell, &mut window);
    assert_eq!(place(&shell, &mut window, 0), left, "still on its way back");
    assert_eq!(place(&shell, &mut window, 1).as_deref(), Some("/right"));
}

#[gpui::test]
fn a_rebuilt_right_pane_swaps_and_retires_on_its_new_folder(cx: &mut TestAppContext) {
    let (shell, mut window) = answered(cx);
    let left = place(&shell, &mut window, 0).unwrap();
    assert_ne!(left, "/right");
    window.update(|_, cx| shell.update(cx, |shell, cx| shell.focus_pane(1, cx)));
    view(&shell, View::List, &mut window);
    pass(GRACE, &mut window);
    view(&shell, View::Dual, &mut window);
    window.update(|window, cx| shell.update(cx, |shell, cx| list(shell, 1, window, cx)));
    swap(&shell, &mut window);
    assert_eq!(place(&shell, &mut window, 0).as_deref(), Some("/right"));
    assert_eq!(place(&shell, &mut window, 1).as_deref(), Some("/right"));
    lands(&shell, &mut window, 0, "/right");
    assert_eq!(
        place(&shell, &mut window, 1).as_deref(),
        Some(left.as_str())
    );
    window.read(|cx| {
        let shell = shell.read(cx);
        assert_eq!((shell.view, shell.focus_side), (View::Dual, 1));
        assert!(shell.dual_focus.retire.idle());
        let back = &shell.panes[1].as_ref().unwrap().nav.history.back;
        assert_eq!(back.last().map(|entry| entry.path.as_str()), Some("/right"));
    });
    lands(&shell, &mut window, 1, &left);
    view(&shell, View::List, &mut window);
    pass(GRACE, &mut window);
    assert!(!kept(&shell, &mut window), "a swapped pane still retires");
    window.read(|cx| assert_eq!(shell.read(cx).launch.paths[1], left));
}

#[gpui::test]
fn a_left_pane_that_cannot_open_leaves_the_right_one_alone(cx: &mut TestAppContext) {
    let (shell, _, mut window) = dual(cx);
    let left = place(&shell, &mut window, 0);
    swap(&shell, &mut window);
    assert_eq!(
        place(&shell, &mut window, 0),
        left,
        "back on its own folder"
    );
    assert_eq!(place(&shell, &mut window, 1).as_deref(), Some("/right"));
}

// The right folder answers only after the grace, so the pane has to outlive it to finish or undo the swap.
#[gpui::test]
fn dual_left_during_the_right_request_never_comes_back_with_one_folder_twice(
    cx: &mut TestAppContext,
) {
    for refused in [true, false] {
        let (shell, mut window) = answered(cx);
        let left = place(&shell, &mut window, 0).unwrap();
        swap(&shell, &mut window);
        lands(&shell, &mut window, 0, "/right");
        assert_eq!(place(&shell, &mut window, 1), Some(left.clone()));
        view(&shell, View::List, &mut window);
        pass(GRACE * 2, &mut window);
        assert!(kept(&shell, &mut window), "the swap still waits for it");
        let want = if refused {
            let event = Event::Refused {
                operation: "scan".into(),
                path: left.clone(),
                message: "No such file or directory".into(),
                mode: 0,
            };
            window.update(|window, cx| {
                shell.update(cx, |shell, cx| shell.receive(1, event, window, cx))
            });
            window.run_until_parked();
            [left.clone(), "/right".to_owned()]
        } else {
            lands(&shell, &mut window, 1, &left);
            ["/right".to_owned(), left.clone()]
        };
        for (side, path) in want.iter().enumerate() {
            assert_eq!(place(&shell, &mut window, side).as_ref(), Some(path));
        }
        // Settled, the pane has its own grace, and what it rests on is what Dual opens again.
        pass(GRACE, &mut window);
        assert!(
            !kept(&shell, &mut window),
            "a settled swap keeps nothing alive"
        );
        view(&shell, View::Dual, &mut window);
        for (side, path) in want.iter().enumerate() {
            assert_eq!(
                place(&shell, &mut window, side).as_ref(),
                Some(path),
                "{refused}"
            );
        }
        shell.update(&mut window, |shell, _| shell.stop_for_app_quit());
    }
}
