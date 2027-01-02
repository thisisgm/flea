//! Mounted List column header resize cursor parity, drag resize, and double-click autofit tests.
use crate::{
    backend::Backend,
    list::{columns::Column, pane::Held},
    state::{tests::shell_with, Shell},
    window::{pane::PaneHost, startup::View},
};
use flea::{
    jsondoc::{parse, Json},
    protocol::{Reply, RowFacts},
};
use gpui::{
    point, px, size, Entity, Modifiers, MouseButton, MouseDownEvent, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use std::rc::Rc;

#[path = "header_cursor_card_tests.rs"]
mod card_tests;

fn mounted(cx: &mut TestAppContext, dual: bool) -> (Entity<Shell>, VisualTestContext) {
    let (backend, _) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = shell_with(backend, cx);
        let rows = vec![
            RowFacts {
                name: "alpha.txt".into(),
                size: 123_456,
                ..Default::default()
            },
            RowFacts {
                name: "beta.txt".into(),
                size: 987_654_321,
                ..Default::default()
            },
        ];
        if let Some(left) = shell.panes[0].as_mut() {
            left.backend = None;
            left.pane.held = Rc::new(Held {
                listing: left.pane.held.listing,
                total: rows.len(),
                start: 0,
                rows: rows.clone(),
            });
        }
        if dual {
            let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
            right
                .pane
                .receive(Reply::Listed {
                    path: "/right".into(),
                    total: rows.len(),
                })
                .unwrap();
            right
                .pane
                .receive(Reply::Rows {
                    start: 0,
                    rows,
                    listing: 2,
                })
                .unwrap();
            shell.panes[1] = Some(right);
            shell.view = View::Dual;
        }
        window.focus(&shell.focus, cx);
        shell
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1100.), px(600.)));
    cx.run_until_parked();
    draw(&mut cx);
    (shell, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn cursor_style(cx: &VisualTestContext) -> Option<String> {
    let want = cx.window_handle().window_id().as_u64();
    let raw = cx.read(|app| app.debug_state().to_string());
    let doc = parse(&raw).expect("valid debug_state JSON");
    let windows = doc
        .get("windows")
        .and_then(Json::as_array)
        .expect("debug_state has windows array");
    let window = windows
        .iter()
        .find(|window| {
            window
                .get("id")
                .and_then(Json::as_f64)
                .is_some_and(|id| id as u64 == want)
        })
        .expect("debug_state contains mounted window");
    match window
        .get("cursor_style")
        .expect("window has cursor_style key")
    {
        Json::Str(name) => Some(name.clone()),
        Json::Null => None,
        other => panic!("unexpected cursor_style JSON value: {other:?}"),
    }
}

fn column_edge(shell: &Entity<Shell>, cx: &VisualTestContext, column: Column) -> Point<Pixels> {
    shell.read_with(cx, |shell, _| {
        let list = shell.panes[0].as_ref().unwrap().list.borrow();
        let header = list.header.drawn.bounds;
        let cell = list.header.drawn.layout.cell(column).unwrap();
        point(header.left() + px(cell.x), header.center().y)
    })
}

fn column_title_center(
    shell: &Entity<Shell>,
    cx: &VisualTestContext,
    column: Column,
) -> Point<Pixels> {
    shell.read_with(cx, |shell, _| {
        let list = shell.panes[0].as_ref().unwrap().list.borrow();
        let header = list.header.drawn.bounds;
        let cell = list.header.drawn.layout.cell(column).unwrap();
        point(
            header.left() + px(cell.x + cell.width / 2.),
            header.center().y,
        )
    })
}

fn header_hot(shell: &Entity<Shell>, cx: &VisualTestContext) -> Option<Column> {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().list.borrow().header.hot
    })
}

fn hover(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn list_header_resize_handle_cursor_drag_and_autofit(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, false);
    let size_title = column_title_center(&shell, &cx, Column::Size);
    hover(&mut cx, size_title);
    assert_eq!(
        cursor_style(&cx),
        None,
        "title text off the resize zone keeps the ordinary cursor"
    );
    assert_eq!(header_hot(&shell, &cx), None);

    let size_edge = column_edge(&shell, &cx, Column::Size);
    hover(&mut cx, size_edge);
    assert_eq!(
        cursor_style(&cx).as_deref(),
        Some("ResizeLeftRight"),
        "enabled Size header divider exposes ResizeLeftRight cursor"
    );
    assert_eq!(
        shell.read_with(&cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().list.borrow().header.hot
        }),
        Some(Column::Size)
    );

    // Inside the 9 px zone (half = 4 px left of edge) stays ResizeLeftRight; just outside returns to ordinary cursor.
    hover(&mut cx, size_edge + point(px(-4.), px(0.)));
    assert_eq!(cursor_style(&cx).as_deref(), Some("ResizeLeftRight"));
    hover(&mut cx, size_edge + point(px(-6.), px(0.)));
    assert_eq!(cursor_style(&cx), None);
    assert_eq!(header_hot(&shell, &cx), None);

    let date_edge = column_edge(&shell, &cx, Column::Date);
    hover(&mut cx, date_edge);
    assert_eq!(
        cursor_style(&cx).as_deref(),
        Some("ResizeLeftRight"),
        "enabled Date header divider exposes ResizeLeftRight cursor"
    );

    // Drag-resizing Size still works cleanly with the handle hitbox registered.
    let before = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .header
            .drawn
            .layout
            .cell(Column::Size)
            .unwrap()
            .width
    });
    hover(&mut cx, size_edge);
    cx.simulate_mouse_down(size_edge, MouseButton::Left, Modifiers::none());
    let finish = size_edge + point(px(-60.), px(0.));
    cx.simulate_mouse_move(finish, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(finish, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(&mut cx);
    let widened = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .view
            .stored
            .get(Column::Size)
    });
    assert_eq!(
        widened,
        Some((before + 60.).round() as u32),
        "drag-resizing Size updates stored width"
    );

    // Double-clicking the moved Size handle still autofits it back from the widened width.
    let moved_edge = column_edge(&shell, &cx, Column::Size);
    hover(&mut cx, moved_edge);
    assert_eq!(cursor_style(&cx).as_deref(), Some("ResizeLeftRight"));
    cx.simulate_event(MouseDownEvent {
        position: moved_edge,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(moved_edge, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(&mut cx);
    let fitted = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .view
            .stored
            .get(Column::Size)
    });
    assert!(
        fitted.is_some() && fitted < widened,
        "double-click autofit shrinks widened Size column: widened={widened:?} fitted={fitted:?}"
    );
}

#[gpui::test]
fn list_header_cursor_excluded_in_dual_search_recent_location_and_stopped(cx: &mut TestAppContext) {
    // Dual view disables List header resize handles and cursor.
    let mut dual_app = cx.clone();
    let (dual_shell, mut dual_cx) = mounted(&mut dual_app, true);
    let dual_edge = column_edge(&dual_shell, &dual_cx, Column::Size);
    hover(&mut dual_cx, dual_edge);
    assert_eq!(
        cursor_style(&dual_cx),
        None,
        "Dual view must not register ResizeLeftRight on List header"
    );
    assert_eq!(
        header_hot(&dual_shell, &dual_cx),
        None,
        "Dual view must keep header.hot cleared"
    );

    // Single-pane List: test Recent Location exclusion, Search exclusion, and stopped exclusion.
    let (shell, mut cx) = mounted(cx, false);
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0]
                .as_mut()
                .unwrap()
                .list
                .borrow_mut()
                .set_recent_place(Some(Default::default()));
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .header
            .drawn
            .layout
            .recent_location
    }));
    let location_edge = column_edge(&shell, &cx, Column::Mode);
    hover(&mut cx, location_edge);
    assert_eq!(
        cursor_style(&cx),
        None,
        "Recent fixed Location handle must not register ResizeLeftRight"
    );
    assert_eq!(
        header_hot(&shell, &cx),
        None,
        "Recent fixed Location handle must keep header.hot cleared"
    );
    let recent_size_edge = column_edge(&shell, &cx, Column::Size);
    hover(&mut cx, recent_size_edge);
    assert_eq!(
        cursor_style(&cx).as_deref(),
        Some("ResizeLeftRight"),
        "enabled Size handle in Recent still exposes ResizeLeftRight"
    );

    // Leave Recent and enter search mode: Size handle must not register ResizeLeftRight.
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.list.borrow_mut().set_recent_place(None);
            host.pane.state.search = true;
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(&mut cx);
    let search_edge = column_edge(&shell, &cx, Column::Size);
    hover(&mut cx, search_edge);
    assert_eq!(
        cursor_style(&cx),
        None,
        "Search mode must not register ResizeLeftRight on List header"
    );
    assert_eq!(
        header_hot(&shell, &cx),
        None,
        "Search mode must keep header.hot cleared"
    );

    // Leave search and stop backend: Size handle must not register ResizeLeftRight.
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.state.search = false;
            host.stopped = true;
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(&mut cx);
    let stopped_edge = column_edge(&shell, &cx, Column::Size);
    hover(&mut cx, stopped_edge);
    assert_eq!(
        cursor_style(&cx),
        None,
        "Stopped pane must not register ResizeLeftRight on List header"
    );
    assert_eq!(
        header_hot(&shell, &cx),
        None,
        "Stopped pane must keep header.hot cleared"
    );
}
