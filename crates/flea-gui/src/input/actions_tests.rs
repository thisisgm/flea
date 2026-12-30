use crate::{backend::Backend, state::tests::shell_with, window::startup::View};
use gpui::TestAppContext;
use std::{cell::Cell, rc::Rc};

#[gpui::test]
fn up_at_row_zero_without_a_frame_reveals_once_and_notifies_once(cx: &mut TestAppContext) {
    let (backend, requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        cx.on_release(move |_, _| drop(requests)).detach();
        shell_with(backend, cx)
    });
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    let _observe = cx.update(|_, cx| cx.observe(&shell, move |_, _| seen.set(seen.get() + 1)));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.view, View::List);
            shell.launch.settings.data = flea::jsondoc::parse(r#"{"wrapAtEnds":false}"#).unwrap();
            shell.keyboard.context = flea::keys::Context::Listing;
            let host = shell.panes[0].as_mut().unwrap();
            host.input.frame = None;
            let held = &host.pane.held;
            host.pane.held = Rc::new(crate::list::pane::Held {
                total: 10_000,
                listing: held.listing,
                start: held.start,
                rows: held.rows.clone(),
            });
            host.pane.cursor = 0;
            host.pane.scroll_to(100_000.);
            assert!(host.pane.scroll_y > 0.);
            assert!(shell.input_action("cursorUp", window, cx));
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!((host.pane.cursor, host.pane.scroll_y), (0, 0.));
        })
    });
    assert_eq!(count.get(), 1, "revealing the cursor repaints");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0].as_mut().unwrap().input.frame = None;
            assert!(shell.input_action("cursorUp", window, cx));
        })
    });
    assert_eq!(count.get(), 1, "an already visible cursor skips repaint");
}

#[gpui::test]
fn up_at_row_zero_with_a_live_frame_only_commits_when_it_reveals(cx: &mut TestAppContext) {
    let (backend, requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        cx.on_release(move |_, _| drop(requests)).detach();
        shell_with(backend, cx)
    });
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    let _observe = cx.update(|_, cx| cx.observe(&shell, move |_, _| seen.set(seen.get() + 1)));
    for scrolled in [false, true] {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                assert_eq!(shell.view, View::List);
                shell.launch.settings.data =
                    flea::jsondoc::parse(r#"{"wrapAtEnds":false}"#).unwrap();
                shell.keyboard.context = flea::keys::Context::Listing;
                let host = shell.panes[0].as_mut().unwrap();
                host.pane.cursor = 0;
                host.pane.scroll_to(if scrolled { 500. } else { 0. });
                assert_eq!(host.pane.scroll_y > 0., scrolled);
                host.input.frame = Some(crate::input::Frame::list(
                    gpui::Bounds::new(
                        gpui::point(gpui::px(0.), gpui::px(0.)),
                        gpui::size(gpui::px(300.), gpui::px(240.)),
                    ),
                    &crate::list::Metrics::at(gpui::px(14.)),
                    &host.pane,
                    Default::default(),
                ));
                host.input.pulled = Some(crate::input::Pull {
                    from: 1,
                    to: 0,
                    listing: host.pane.held.listing,
                });

                assert!(shell.input_action("cursorUp", window, cx));
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!((host.pane.cursor, host.pane.scroll_y), (0, 0.));
                assert_eq!(host.input.pulled.is_none(), scrolled);
            })
        });
        assert_eq!(count.get(), usize::from(scrolled));
    }
}
