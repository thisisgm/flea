//! The live Shell must mount Grid and route the same input and read-only IPC as the native window.
use crate::{
    backend::Backend,
    ipc::server::Event,
    state::{tests::shell_with, Shell},
    window::startup::View,
};
use flea::ipc::wire::{Reply, Request};
use gpui::{AppContext, Context, KeyDownEvent, Keystroke, TestAppContext, WindowHandle};

#[path = "pb_path_anchor_tests.rs"]
mod pb_path_anchor_tests;

pub(super) fn named_shell(backend: Backend, cx: &mut Context<Shell>) -> Shell {
    let mut shell = shell_with(backend, cx);
    let held = &mut shell.panes[0].as_mut().unwrap().pane.held;
    for (index, row) in std::rc::Rc::get_mut(held)
        .unwrap()
        .rows
        .iter_mut()
        .enumerate()
    {
        row.name = format!("file-{index}.txt");
        row.icon = "text-plain".into();
        row.mode = 0o100644;
    }
    shell
}

// The request receiver stays with the caller, so a window send reaches a live backend.
pub(super) fn open(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<Shell>,
    impl FnMut() -> Option<(usize, usize)> + use<>,
) {
    let (backend, requests) = Backend::test_channel();
    (cx.add_window(|_, cx| named_shell(backend, cx)), requests)
}

pub(super) fn frame(cx: &mut TestAppContext, handle: WindowHandle<Shell>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

pub(super) fn presented_frame(cx: &mut TestAppContext, handle: WindowHandle<Shell>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .unwrap();
    frame(cx, handle);
}

pub(super) fn call(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    name: &str,
    arguments: &[&str],
) -> Reply {
    handle
        .update(cx, |shell, window, cx| {
            let (answer, receive) = std::sync::mpsc::sync_channel(1);
            shell.ipc(
                Event::Call {
                    request: Request::Call {
                        target: "flea".into(),
                        function: name.into(),
                        arguments: arguments.iter().map(|s| (*s).into()).collect(),
                    },
                    answer,
                },
                window,
                cx,
            );
            receive.try_recv().unwrap().reply
        })
        .unwrap()
}

pub(super) fn key(cx: &mut TestAppContext, handle: WindowHandle<Shell>, name: &str) {
    handle
        .update(cx, |shell, window, cx| {
            shell.key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse_with_os(name, gpui::OperatingSystem::Linux)
                        .unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
        })
        .unwrap();
    frame(cx, handle);
}

#[gpui::test]
fn u10_live_grid_reader_tracks_drawn_columns_and_hidden_grid_uses_list_stride(
    cx: &mut TestAppContext,
) {
    let (handle, _requests) = open(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::Grid, window, cx)
        })
        .unwrap();
    frame(cx, handle);
    let reply = call(cx, handle, "gridColumns", &[]);
    assert_eq!(reply.code, 0, "Grid must be registered in the live window");
    let columns: usize = reply.stdout.trim().parse().unwrap();
    assert!(columns > 1);
    key(cx, handle, "down");
    assert_eq!(
        call(cx, handle, "cursor", &[]),
        Reply::value(columns.to_string())
    );
    key(cx, handle, "right");
    assert_eq!(
        call(cx, handle, "cursor", &[]),
        Reply::value((columns + 1).to_string())
    );
    key(cx, handle, "up");
    assert_eq!(call(cx, handle, "cursor", &[]), Reply::value("1"));
    key(cx, handle, "left");
    key(cx, handle, "left");
    assert_eq!(
        call(cx, handle, "cursor", &[]),
        Reply::value("0"),
        "left edge consumes the key"
    );
    handle
        .update(cx, |shell, _, _| shell.keyboard.set_composing(true))
        .unwrap();
    key(cx, handle, "right");
    assert_eq!(
        call(cx, handle, "cursor", &[]),
        Reply::value("0"),
        "composition owns sideways keys too"
    );
    handle
        .update(cx, |shell, _, _| shell.keyboard.set_composing(false))
        .unwrap();
    handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::List, window, cx)
        })
        .unwrap();
    frame(cx, handle);
    assert_eq!(call(cx, handle, "gridColumns", &[]), Reply::value("1"));
    key(cx, handle, "down");
    assert_eq!(call(cx, handle, "cursor", &[]), Reply::value("1"));
}

#[gpui::test]
fn u10_live_grid_caption_and_rect_exist_only_for_painted_tiles(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::Grid, window, cx)
        })
        .unwrap();
    frame(cx, handle);
    assert_eq!(call(cx, handle, "gridCaptionState", &["0"]).code, 0);
    let rect = call(cx, handle, "rowRect", &["0"]);
    assert_eq!(rect.code, 0, "row adapter must read the drawn Grid");
    assert_eq!(rect.stdout.split_whitespace().count(), 4);
    assert_eq!(
        call(cx, handle, "gridCaptionState", &["999"]),
        Reply::value("{}")
    );
    assert_eq!(call(cx, handle, "rowRect", &["999"]), Reply::value(""));
    assert_eq!(call(cx, handle, "rowRect", &["-1"]), Reply::value(""));
    assert_eq!(
        call(cx, handle, "thumbnailPolicyState", &[]).code,
        0,
        "the thumbnail policy reader answers beside the drawn Grid"
    );
}

#[gpui::test]
fn grid_high_contrast_outlines_only_the_cursor_after_focus_moves(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let other = handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::Grid, window, cx);
            window.activate_window();
            window.focus(&shell.focus, cx);
            cx.focus_handle()
        })
        .unwrap();
    cx.run_until_parked();

    for (focused, high_contrast, selected, expected) in [
        (true, false, [1].as_slice(), [true, false, false]),
        (false, false, [1].as_slice(), [false, false, false]),
        (true, true, [1].as_slice(), [true, false, false]),
        (false, true, [1].as_slice(), [true, false, false]),
        (false, true, [0, 1].as_slice(), [true, false, false]),
    ] {
        handle
            .update(cx, |shell, window, cx| {
                shell.panes[0].as_mut().unwrap().selected = selected.to_vec();
                let target = if focused { &shell.focus } else { &other };
                window.focus(target, cx);
                assert_eq!(shell.list_states(0, window, cx).focused, focused);
                let mut theme = cx
                    .try_global::<crate::palette::Theme>()
                    .copied()
                    .unwrap_or_default();
                theme.high_contrast = high_contrast;
                cx.set_global(theme);
            })
            .unwrap();
        frame(cx, handle);
        handle
            .update(cx, |shell, window, cx| {
                use crate::window::glass::producers::{self, Producer};
                let state = shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .grid
                    .as_ref()
                    .unwrap()
                    .state
                    .borrow();
                let ink = state.ink.unwrap();
                let plane = producers::color(Producer::Listing, ink.background, window, cx);
                let wash = if selected.contains(&0) {
                    ink.selection.fill
                } else {
                    let foreground = if focused { ink.accent } else { ink.foreground };
                    foreground.opacity(crate::list::CURSOR_WASH)
                };
                let (_, edge) = crate::palette::Selection::stroke(plane, wash, ink.accent_frame);
                let layout = state.layout.as_ref().unwrap();
                let scale = window.scale_factor();
                let quads = window.painted_quads();
                for (row, outlined) in expected.into_iter().enumerate() {
                    let drawn = state.drawn_row(row).unwrap();
                    assert_eq!(
                        (drawn.cursor, drawn.selected),
                        (row == 0, selected.contains(&row))
                    );
                    let frame = layout.frame(drawn.cell);
                    let close = |a: f32, b: f32| (a / scale - b).abs() < 0.1;
                    let outline = quads.iter().find(|quad| {
                        quad.border_style == gpui::BorderStyle::Solid
                            && quad.border_widths.top.0 > 0.
                            && close(
                                quad.bounds.origin.x.0,
                                f32::from(state.bounds.origin.x) + frame.x,
                            )
                            && close(
                                quad.bounds.origin.y.0,
                                f32::from(state.bounds.origin.y) + frame.y,
                            )
                            && close(quad.bounds.size.width.0, frame.width)
                            && close(quad.bounds.size.height.0, frame.height)
                    });
                    assert_eq!(
                        outline.is_some(),
                        outlined,
                        "row {row}, focus={focused}, contrast={high_contrast}"
                    );
                    if let Some(outline) = outline {
                        assert_eq!(outline.border_color, edge, "row {row} cursor outline ink");
                    }
                }
            })
            .unwrap();
    }
}
