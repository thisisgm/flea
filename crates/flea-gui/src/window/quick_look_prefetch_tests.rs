use super::*;
use crate::{backend::Backend, state::tests::shell_with, window::startup::View};
use gpui::TestAppContext;

#[gpui::test]
fn grid_picture_ready_spawns_no_prefetch_for_invisible_png_or_svg(cx: &mut TestAppContext) {
    let (backend, _lines) = Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
    let draw = |window: &mut Window, cx: &mut gpui::App| {
        window.refresh();
        window.draw(cx).clear(cx);
    };
    let picture = |name: &str| RowFacts {
        name: name.into(),
        icon: "image-png".into(),
        ..Default::default()
    };
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_view(View::Grid, window, cx));
        draw(window, cx);
        let (cursor, stride) = shell.read_with(cx, |shell, _| {
            let pane = shell.panes[0].as_ref().unwrap();
            let state = pane.grid.as_ref().unwrap().state.borrow();
            (
                state.drawn().last().unwrap().listing,
                state.layout.as_ref().unwrap().columns,
            )
        });
        assert!(stride > 1);
        let set_rows = |shell: &mut Shell, visible| {
            let pane = shell.panes[0].as_mut().unwrap();
            pane.pane.cursor = cursor;
            let held = &pane.pane.held;
            let mut rows = held.rows.clone();
            rows[cursor + 1] = picture("hidden.png");
            rows[cursor + stride] = picture("hidden.svg");
            if visible {
                rows[cursor - 1] = picture("visible.png");
            }
            pane.pane.held = std::rc::Rc::new(crate::pane::Held {
                start: held.start,
                listing: held.listing,
                total: held.total,
                rows,
            });
        };
        shell.update(cx, |shell, _| set_rows(shell, false));
        draw(window, cx);
        let view = shell.update(cx, |shell, cx| {
            let host = shell.quick_look_host(0, window, cx);
            host.row = Some(cursor);
            let view = host.view.clone();
            view.update(cx, |look, cx| {
                look.open(
                    Subject {
                        name: "current.png".into(),
                        hidden: false,
                        icon: "image-png".into(),
                        mode: 0o100644,
                        state: State::Image,
                        shape: Shape::unknown(State::Image),
                        body: Body::Image {
                            path: "/files/current.png".into(),
                            w: 0.,
                            h: 0.,
                        },
                    },
                    false,
                    cx,
                );
            });
            view
        });
        let before = view.read(cx).prefetch_epoch();
        shell.update(cx, |shell, cx| {
            shell.quick_look_event(Event::PictureReady, window, cx)
        });
        assert_eq!(
            view.read(cx).prefetch_epoch(),
            before,
            "invisible rows never start a worker"
        );
        shell.update(cx, |shell, _| set_rows(shell, true));
        draw(window, cx);
        shell.update(cx, |shell, cx| {
            shell.quick_look_event(Event::PictureReady, window, cx)
        });
        assert!(view.read(cx).prefetch_epoch() > before);
    });
}
