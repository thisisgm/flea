//! The six view readers run through the live window dispatcher and the List's actual frames.
use crate::{
    backend::{Backend, Event as BackendEvent},
    ipc::server::Event,
    list::pane::{Held, ROW_HEIGHT},
    state::{tests::shell_with, Shell},
    window::startup::View,
};
use flea::{
    ipc::wire::{Reply, Request},
    protocol::RowFacts,
};
use gpui::{px, size, AppContext, TestAppContext, WindowHandle};
use std::rc::Rc;

#[path = "view_geometry_tests.rs"]
mod geometry;

fn context() -> TestAppContext {
    TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build()
}

fn held(listing: usize, start: usize, total: usize, name: &str) -> Rc<Held> {
    Rc::new(Held {
        listing,
        start,
        total,
        rows: (start..(start + 320).min(total))
            .map(|index| RowFacts {
                name: format!("{name}-{index}"),
                size: 26,
                icon: "text-plain".into(),
                mode: 0o100644,
                ..RowFacts::default()
            })
            .collect(),
    })
}

fn open(cx: &mut TestAppContext, backend: Backend) -> WindowHandle<Shell> {
    cx.open_window(size(px(900.), px(600.)), |_, cx| {
        let mut shell = shell_with(backend, cx);
        shell.panes[0].as_mut().unwrap().pane.held = held(2, 0, 100_000, "file");
        shell
    })
}

fn draw(cx: &mut TestAppContext, handle: WindowHandle<Shell>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
    })
    .unwrap();
}

fn call(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    function: &str,
    arguments: &[&str],
) -> Reply {
    handle
        .update(cx, |shell, window, cx| {
            call_now(shell, window, cx, function, arguments)
        })
        .unwrap()
}

fn call_now(
    shell: &mut Shell,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Shell>,
    function: &str,
    arguments: &[&str],
) -> Reply {
    let (answer, receive) = std::sync::mpsc::sync_channel(1);
    shell.ipc(
        Event::Call {
            request: Request::Call {
                target: "flea".into(),
                function: function.into(),
                arguments: arguments.iter().map(|value| (*value).into()).collect(),
            },
            answer,
        },
        window,
        cx,
    );
    receive.try_recv().expect("the live reader answered").reply
}

fn value(cx: &mut TestAppContext, handle: WindowHandle<Shell>, function: &str) -> String {
    let reply = call(cx, handle, function, &[]);
    assert_eq!(reply.code, 0, "{function}: {}", reply.stderr);
    reply.stdout.trim_end_matches('\n').into()
}

#[test]
fn u02_live_readers_follow_the_drawn_window_without_fetching_rows() {
    let mut cx = context();
    let (backend, mut requests) = Backend::test_channel();
    let window = open(&mut cx, backend);
    draw(&mut cx, window);
    assert_eq!(value(&mut cx, window, "viewMode"), "list");
    assert_eq!(value(&mut cx, window, "drawnCount"), "100000");
    assert_eq!(
        call(&mut cx, window, "rowAt", &["0"]),
        Reply::value("file-0|file|26 B")
    );
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("file-0")
    );
    for index in ["-1", "31", "99999", "100000"] {
        assert_eq!(
            call(&mut cx, window, "rowAt", &[index]),
            Reply::value("loading")
        );
        assert_eq!(
            call(&mut cx, window, "visibleRowName", &[index]),
            Reply::value("")
        );
    }
    let (height, row, header) = window
        .update(&mut cx, |shell, _, _| {
            let list = shell.panes[0].as_ref().unwrap().list.borrow();
            (
                f32::from(list.drawn.bounds.size.height),
                list.drawn.metrics.row,
                list.drawn.metrics.header,
            )
        })
        .unwrap();
    assert_eq!(
        value(&mut cx, window, "visibleRows"),
        (height / row).ceil().max(1.).to_string()
    );
    assert_eq!(
        value(&mut cx, window, "viewEndY"),
        // reader-port-c: the end includes the header extent, as v0.3.12's contentHeight does.
        (100_000. * row + header - height).round().to_string()
    );
    assert!(
        requests().is_none(),
        "readers fetched rows from the backend"
    );

    window
        .update(&mut cx, |shell, _, _| {
            shell.panes[0]
                .as_mut()
                .unwrap()
                .pane
                .scroll_to(600. * ROW_HEIGHT);
        })
        .unwrap();
    draw(&mut cx, window);
    assert!(
        requests().is_some(),
        "the real frame asked for its missing window"
    );
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["600"]),
        Reply::value("")
    );
    assert_eq!(
        call(&mut cx, window, "rowAt", &["600"]),
        Reply::value("loading")
    );
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("")
    );
    assert_eq!(value(&mut cx, window, "drawnCount"), "100000");
    assert!(
        requests().is_none(),
        "a loading-row read fetched or scanned the directory"
    );
    for listing in [99, 2] {
        window
            .update(&mut cx, |shell, window, cx| {
                let request = shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .pane
                    .requests
                    .outstanding
                    .unwrap();
                let mut rows = held(listing, request.start, 100_000, "file").rows.clone();
                rows.truncate(request.count);
                shell.receive(
                    0,
                    BackendEvent::Reply(flea::protocol::Reply::Rows {
                        start: request.start,
                        rows,
                        listing,
                    }),
                    window,
                    cx,
                );
            })
            .unwrap();
        draw(&mut cx, window);
        let expected = if listing == 2 { "file-600" } else { "" };
        assert_eq!(
            call(&mut cx, window, "visibleRowName", &["600"]),
            Reply::value(expected)
        );
    }
    assert_eq!(
        call(&mut cx, window, "rowAt", &["600"]),
        Reply::value("file-600|file|26 B")
    );
}

#[test]
fn u02_readers_hold_the_painted_snapshot_until_the_next_frame() {
    let mut cx = context();
    let (backend, _requests) = Backend::test_channel();
    let window = open(&mut cx, backend);
    draw(&mut cx, window);
    window
        .update(&mut cx, |shell, _, _| {
            shell.panes[0].as_mut().unwrap().pane.held = held(3, 0, 2, "new");
        })
        .unwrap();
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("file-0")
    );
    assert_eq!(
        call(&mut cx, window, "rowAt", &["0"]),
        Reply::value("file-0|file|26 B")
    );
    assert_eq!(value(&mut cx, window, "drawnCount"), "100000");
    draw(&mut cx, window);
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("new-0")
    );
    assert_eq!(value(&mut cx, window, "drawnCount"), "2");
    assert!(value(&mut cx, window, "viewEndY").parse::<i64>().unwrap() < 0);

    window
        .update(&mut cx, |shell, _, _| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            pane.fail("backend", "", "", 0, pane.now());
        })
        .unwrap();
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("new-0")
    );
    assert_eq!(
        call(&mut cx, window, "rowAt", &["0"]),
        Reply::value("new-0|file|26 B")
    );
    assert_eq!(value(&mut cx, window, "drawnCount"), "2");
    draw(&mut cx, window);
    assert_eq!(
        call(&mut cx, window, "rowAt", &["0"]),
        Reply::value("loading")
    );
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("")
    );
    assert_eq!(value(&mut cx, window, "drawnCount"), "0");
    assert_eq!(call(&mut cx, window, "rowThumb", &["0"]), Reply::value(""));
}

#[test]
fn u02_readers_follow_dual_pane_focus_and_only_report_the_mounted_view() {
    let mut cx = context();
    let (backend, _requests) = Backend::test_channel();
    let window = open(&mut cx, backend);
    window
        .update(&mut cx, |shell, _, cx| {
            let mut right =
                crate::window::pane::PaneHost::new("/right".into(), None, 500., &shell.locale);
            right.pane.held = held(4, 0, 3, "right");
            right.pane.state.kind = crate::pane::states::Kind::Ready;
            shell.panes[1] = Some(right);
            shell.view = View::Dual;
            shell.focus_pane(1, cx);
        })
        .unwrap();
    draw(&mut cx, window);
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("right-0")
    );
    assert_eq!(value(&mut cx, window, "drawnCount"), "3");
    assert_eq!(value(&mut cx, window, "viewMode"), "list");
    window
        .update(&mut cx, |shell, _, cx| shell.focus_pane(0, cx))
        .unwrap();
    assert_eq!(
        call(&mut cx, window, "visibleRowName", &["0"]),
        Reply::value("file-0")
    );
    window
        .update(&mut cx, |shell, window, cx| {
            shell.set_view(View::Grid, window, cx);
            assert_eq!(shell.view, View::Grid);
            assert_eq!(
                call_now(shell, window, cx, "viewMode", &[]),
                Reply::value("list")
            );
        })
        .unwrap();
    draw(&mut cx, window);
    assert_eq!(value(&mut cx, window, "viewMode"), "grid");
}

#[path = "view_tests_drawn_view.rs"]
mod drawn_view;
