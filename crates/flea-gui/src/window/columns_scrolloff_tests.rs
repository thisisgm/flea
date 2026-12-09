//! B95 in Columns: Up and Down from a cursor inside the scrolloff margin keep the Active track where it is.
use super::{host, scroll::mounted};
use crate::{columns::geometry::Slot, state::Shell};
use gpui::{TestAppContext, VisualTestContext, WindowHandle};

fn active(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> (f32, f32, usize) {
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let paint = host
                .columns
                .as_ref()
                .unwrap()
                .painters
                .get(Slot::Active)
                .unwrap()
                .borrow();
            let drawn = paint.drawn.as_ref().unwrap();
            (drawn.row_height, host.pane.scroll_y, host.pane.cursor)
        })
        .unwrap()
}

fn press(cx: &mut TestAppContext, handle: WindowHandle<Shell>, key: &str) -> (f32, usize) {
    VisualTestContext::from_window(handle.into(), cx).simulate_keystrokes(key);
    cx.run_until_parked();
    host::frame(cx, handle);
    let (_, scroll, cursor) = active(cx, handle);
    (scroll, cursor)
}

#[test]
fn b95_columns_steps_inside_the_margin_keep_the_active_track() {
    let mut cx = host::context();
    let handle = mounted(&mut cx);
    let (row, _, _) = active(&mut cx, handle);
    let scroll = 10. * row + 7.;
    host::change(&mut cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.scroll_to(scroll);
        host.pane.cursor = 11;
    });
    host::frame(&mut cx, handle);
    assert_eq!(active(&mut cx, handle).1, scroll);
    let (after, cursor) = press(&mut cx, handle, "down");
    assert_eq!(cursor, 12);
    assert_eq!(
        after, scroll,
        "Down inside the top margin moved the Active track from {scroll} to {after}"
    );
    let (after, cursor) = press(&mut cx, handle, "up");
    assert_eq!(cursor, 11);
    assert_eq!(
        after,
        scroll - row,
        "Up toward the top edge scrolls by the step and keeps the offset"
    );
}
