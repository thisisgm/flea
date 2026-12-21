use super::{control_key, edit, frame, open, View};
use crate::{
    input::Frame,
    tabs::state::{pack, Tab},
};
use gpui::{Bounds, MouseMoveEvent, TestAppContext};
use std::{cell::Cell, rc::Rc};

fn stale_frame(shell: &mut crate::state::Shell) {
    let host = shell.panes[0].as_mut().unwrap();
    host.input.frame = Some(Frame::list(
        Bounds::default(),
        &host.list.borrow().file_metrics(),
        &host.pane,
        Default::default(),
    ));
}

#[gpui::test]
fn atomicity_tab_switch_from_grid_retires_stale_hit_boxes(cx: &mut TestAppContext) {
    for (name, view) in [("list", View::List), ("columns", View::Columns)] {
        let (handle, _requests) = open(cx);
        frame(cx, handle);
        edit(cx, handle, |shell, window, cx| {
            shell.set_view(View::Grid, window, cx)
        });
        frame(cx, handle);
        edit(cx, handle, |shell, window, cx| {
            let mut destination = Tab::at("/other");
            destination.view = name;
            shell.strip.tabs[0].tabs = Some(pack(vec![Tab::at("/files"), destination], 0, None));
            stale_frame(shell);
            assert!(shell.tab_action("tabNext", window, cx));
            assert_eq!(shell.view, View::Grid);
            assert!(shell.panes[0].as_ref().unwrap().pane.swap.holding);
            let listing = shell.pane(0).unwrap().held.listing + 1;
            for reply in [
                flea::protocol::Reply::Listed {
                    path: "/other".into(),
                    total: 1,
                },
                flea::protocol::Reply::Rows {
                    start: 0,
                    rows: vec![flea::protocol::RowFacts::default()],
                    listing,
                },
            ] {
                shell.receive(0, crate::backend::Event::Reply(reply), window, cx);
            }
            assert_eq!(shell.view, view);
            assert!(shell.panes[0].as_ref().unwrap().input.frame.is_none());
        });
    }
}

#[gpui::test]
fn atomicity_exiting_contents_restores_grid_through_the_view_transition(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    frame(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        shell.set_view(View::Grid, window, cx);
        shell.panes[0]
            .as_mut()
            .unwrap()
            .search
            .owner
            .session
            .wire
            .contents = true;
    });
    control_key(cx, handle, "g");
    edit(cx, handle, |shell, window, cx| {
        assert_eq!(shell.view, View::List);
        stale_frame(shell);
        assert!(shell.search_key(
            &gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("escape").unwrap(),
                is_held: false,
                prefer_character_input: false,
            },
            window,
            cx,
        ));
        assert_eq!(shell.view, View::Grid);
        assert!(shell.panes[0].as_ref().unwrap().input.frame.is_none());
    });
}

#[gpui::test]
fn atomicity_blocked_pointer_notifies_once_when_clearing_hover(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    frame(cx, handle);
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let _watch = handle
        .update(cx, |root, _, cx| {
            cx.observe(&root.shell, move |_, _, _| seen.set(seen.get() + 1))
        })
        .unwrap();
    edit(cx, handle, |shell, window, cx| {
        shell.input.blocked = true;
        shell.panes[0].as_mut().unwrap().input.hovered = Some(0);
        shell.pointer_move(0, &MouseMoveEvent::default(), false, window, cx);
        assert!(shell.panes[0].as_ref().unwrap().input.hovered.is_none());
    });
    assert_eq!(notifications.get(), 1);
    edit(cx, handle, |shell, window, cx| {
        shell.pointer_move(0, &MouseMoveEvent::default(), false, window, cx);
    });
    assert_eq!(notifications.get(), 1);
}

#[gpui::test]
fn atomicity_tab_switch_keeps_grid_until_destination_coverage(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    frame(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        shell.set_view(View::Grid, window, cx)
    });
    frame(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        let mut destination = Tab::at("/files");
        destination.cursor = 999;
        shell.strip.tabs[0].tabs = Some(pack(vec![Tab::at("/files"), destination], 0, None));
        assert!(shell.tab_action("tabNext", window, cx));
        assert_eq!(shell.view, View::Grid);
        assert!(!shell.panes[0]
            .as_ref()
            .unwrap()
            .grid
            .as_ref()
            .unwrap()
            .band_ready());
    });
}

#[gpui::test]
fn atomicity_exiting_search_keeps_columns_chosen_during_search(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    frame(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        shell.set_view(View::Grid, window, cx);
        shell.panes[0]
            .as_mut()
            .unwrap()
            .search
            .owner
            .session
            .wire
            .contents = true;
    });
    control_key(cx, handle, "g");
    edit(cx, handle, |shell, window, cx| {
        assert_eq!(shell.view, View::List);
        assert!(shell.panes[0].as_ref().unwrap().search.owner.active());
        shell.set_view(View::Columns, window, cx);
        assert_eq!(shell.view, View::Columns);
        assert!(shell.panes[0].as_ref().unwrap().search.owner.active());
        shell.search_leave(0, window, cx);
        assert_eq!(shell.view, View::Columns);
        assert!(!shell.panes[0].as_ref().unwrap().search.owner.active());
    });
}
