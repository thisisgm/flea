//! Page events through the main grid use its measured viewport and one zoom step.
use super::{grid, scroll_and_max};
use crate::{
    grid::join_tests::{frame, open},
    state::Shell,
    window::startup::View,
};
use gpui::{
    point, px, size, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    WindowHandle,
};

fn resize(cx: &mut TestAppContext, handle: WindowHandle<Shell>, height: f32) {
    VisualTestContext::from_window(handle.into(), cx).simulate_resize(size(px(960.), px(height)));
    frame(cx, handle);
}

fn page(cx: &mut TestAppContext, handle: WindowHandle<Shell>, y: f32, control: bool) {
    handle
        .update(cx, |shell, window, cx| {
            let host = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            let event = ScrollEvent {
                position: host.state.borrow().bounds.center(),
                delta: ScrollDelta::Pages(point(0., y)),
                modifiers: Modifiers {
                    control,
                    ..Modifiers::none()
                },
                ..Default::default()
            };
            shell.wheel(&event, window, cx);
        })
        .unwrap();
}

#[gpui::test]
fn page_scroll_grid_uses_the_pane_height(cx: &mut TestAppContext) {
    let handle = grid(cx);
    let mut moved = Vec::new();
    let mut expected = Vec::new();
    for height in [520., 840.] {
        resize(cx, handle, height);
        let pane_height = handle
            .update(cx, |shell, window, _| {
                let view = &shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap().view;
                assert!(view.size.1 < f32::from(window.viewport_size().height));
                view.size.1
            })
            .unwrap();
        let (before, max) = scroll_and_max(cx, handle);
        assert!(max - before > height);
        page(cx, handle, -1., false);
        moved.push(scroll_and_max(cx, handle).0 - before);
        expected.push(pane_height);
    }
    assert_eq!(moved, expected);
}

#[gpui::test]
fn page_scroll_grid_zoom_takes_one_step_at_each_window_height(cx: &mut TestAppContext) {
    let mut sizes = Vec::new();
    for height in [520., 840.] {
        let (handle, _requests) = open(cx);
        resize(cx, handle, height);
        handle
            .update(cx, |shell, window, cx| {
                shell.set_view(View::Grid, window, cx)
            })
            .unwrap();
        frame(cx, handle);
        page(cx, handle, 1., true);
        sizes.push(
            handle
                .update(cx, |shell, _, _| {
                    shell.panes[0]
                        .as_ref()
                        .unwrap()
                        .grid
                        .as_ref()
                        .unwrap()
                        .view
                        .thumb
                        .name()
                })
                .unwrap(),
        );
    }
    assert_eq!(sizes, ["large", "large"]);
}
