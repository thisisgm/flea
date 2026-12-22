//! A stored column order in the live window: it redraws at once, and a title tap or an edge drag reaches the column drawn there.
use super::{ask, frame, open};
use crate::{
    list::{bench, columns::Column},
    state::Shell,
};
use gpui::{
    point, px, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    WindowHandle,
};

const REORDERED: &str = r#"{"columns":["name","mode","size","date","kind"],"columnOrder":["kind","date","size","mode","created"]}"#;

fn apply(cx: &mut TestAppContext, handle: WindowHandle<Shell>, patch: &str) {
    let patch = flea::jsondoc::parse(patch).unwrap();
    handle
        .update(cx, |shell, window, cx| {
            let data = flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
            shell.apply_settings(data, window, cx);
        })
        .unwrap();
    frame(cx, handle);
}

#[test]
fn a_new_order_redraws_the_header_and_every_row_without_a_restart() {
    let mut cx = bench::real_cx();
    let handle = open(&mut cx);
    apply(
        &mut cx,
        handle,
        r#"{"columns":["name","mode","size","date","kind"]}"#,
    );
    let set = |cx: &mut TestAppContext| ask(cx, handle, "columnSet", &["0"]);
    assert_eq!(
        set(&mut cx),
        "name,mode,size,date,kind|name,mode,size,date,kind"
    );
    apply(&mut cx, handle, REORDERED);
    assert_eq!(
        set(&mut cx),
        "name,kind,date,size,mode|name,kind,date,size,mode"
    );
    let x = |cx: &mut TestAppContext, name: &str| -> f32 {
        let rect = ask(cx, handle, "headerCellRect", &[name]);
        rect.split('|').next().unwrap().parse().unwrap()
    };
    let xs = ["name", "kind", "date", "size", "mode"].map(|name| x(&mut cx, name));
    assert!(xs.is_sorted_by(|a, b| a < b), "{xs:?}");
    // The hidden Created collapses onto the right end, where the order puts it.
    assert!(x(&mut cx, "created") > xs[4]);
}

// Seeded as the document the window opened with, so no listing is in flight and a tap can sort.
fn reordered(cx: &mut TestAppContext) -> WindowHandle<Shell> {
    let handle = open(cx);
    handle
        .update(cx, |shell, _, _| {
            shell.launch.settings.data = flea::jsondoc::parse(REORDERED).unwrap();
        })
        .unwrap();
    frame(cx, handle);
    handle
}

/// A drawn cell's left edge in the window, and its width.
fn header(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    column: Column,
) -> (Point<Pixels>, f32) {
    handle
        .update(cx, |shell, _, _| {
            let list = shell.panes[0].as_ref().unwrap().list.borrow();
            let (bounds, layout) = (list.header.drawn.bounds, list.header.drawn.layout);
            let cell = layout.cell(column).unwrap();
            let edge = point(bounds.left() + px(cell.x), bounds.center().y);
            (edge, cell.width)
        })
        .unwrap()
}

#[test]
fn an_edge_drag_resizes_the_column_drawn_there() {
    let mut cx = bench::real_cx();
    let handle = reordered(&mut cx);
    let (edge, width) = header(&mut cx, handle, Column::Kind);
    let mut cx = VisualTestContext::from_window(handle.into(), &cx);
    let none = Modifiers::default();
    cx.simulate_mouse_move(edge, None, none);
    cx.simulate_mouse_down(edge, MouseButton::Left, none);
    let finish = edge - point(px(40.), px(0.));
    cx.simulate_mouse_move(finish, Some(MouseButton::Left), none);
    cx.simulate_mouse_up(finish, MouseButton::Left, none);
    frame(&mut cx, handle);
    let stored = handle
        .update(&mut cx, |shell, _, _| {
            let stored = shell.panes[0].as_ref().unwrap().list.borrow().view.stored;
            Column::ALL.map(|column| stored.get(column))
        })
        .unwrap();
    assert_eq!(stored, [None, None, None, None, Some((width + 40.) as u32)]);
}

#[test]
fn a_title_tap_sorts_by_the_column_drawn_there() {
    for (column, mark) in [
        (Column::Kind, "kind:"),
        (Column::Date, "mtime:"),
        (Column::Size, "size:"),
        // Mode has no order of its own, wherever it stands.
        (Column::Mode, "name:asc"),
    ] {
        let mut cx = bench::real_cx();
        let handle = reordered(&mut cx);
        let (edge, width) = header(&mut cx, handle, column);
        let title = edge + point(px(width / 2.), px(0.));
        let mut cx = VisualTestContext::from_window(handle.into(), &cx);
        cx.simulate_mouse_move(title, None, Modifiers::default());
        cx.simulate_click(title, Modifiers::default());
        frame(&mut cx, handle);
        let sorted = ask(&mut cx, handle, "sortMark", &[]);
        assert!(sorted.starts_with(mark), "{column:?} sorted {sorted}");
    }
}
