//! The user's own scroll outlives a returned row whose window is still out.
use super::{
    child, close, first_pair, name, open_deep, receive, serve, step, stood, unheld_landing, DEEP,
    TOTAL, VIEWS,
};
use crate::{
    backend::Event as BackendEvent,
    columns::geometry::Slot,
    input::{
        scroll::{Bar, Grab},
        Frame,
    },
    state::Shell,
    window::navigate::Step,
};
use gpui::{
    point, px, size, Entity, Modifiers, MouseButton, MouseDownEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, TestAppContext, TouchPhase, VisualTestContext,
};

#[path = "return_glide_tests.rs"]
mod glide;
#[path = "return_held_tests.rs"]
mod held;

// Up located the row and stands on its line, and the window that holds the row is still out.
fn located(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    step(shell, cx, 0, Step::OpenCursor);
    let inside = format!("/files/{}", name(DEEP));
    serve(shell, cx, 0, &inside, &child());
    step(shell, cx, 0, Step::Up);
    let reply = unheld_landing(shell, cx);
    receive(shell, cx, 0, reply);
    draw(cx);
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.cursor, DEEP);
        assert!(pane.held.row(DEEP).is_none() && !pane.busy());
        assert!(pane.requests.outstanding.is_some(), "its window is out");
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

fn scroll(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> f32 {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        host.grid
            .as_ref()
            .filter(|grid| grid.view.visible)
            .map_or(host.pane.scroll_y, |grid| grid.view.scroll)
    })
}

// A point over the rows, and the scrollbar handle's own middle.
fn points(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Point<Pixels>, Point<Pixels>) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let frame = host.input.frame.expect("a drawn frame");
        let bar = Bar::new(frame);
        let handle = point(
            frame.bounds.right() - px(frame.lane / 2.),
            frame.bounds.top() + px(bar.offset + bar.handle / 2.),
        );
        (frame.bounds.center(), handle)
    })
}

// Along the track to rows not held yet; a Grid waits at its top until the row's window lands.
fn far(view: &str) -> f32 {
    if view == "grid" {
        400.
    } else {
        -150.
    }
}

fn all() -> Vec<flea::protocol::RowFacts> {
    super::folders(TOTAL)
}

#[gpui::test]
fn a_wheel_scroll_outlives_the_returned_rows_window(cx: &mut TestAppContext) {
    for view in VIEWS {
        let pixels = ScrollDelta::Pixels(point(px(0.), px(-6.)));
        let notch = ScrollDelta::Lines(point(0., -0.25));
        for (delta, phases) in [
            (pixels, &[TouchPhase::Moved][..]),
            (pixels, &[TouchPhase::Started, TouchPhase::Moved][..]),
            (notch, &[TouchPhase::Moved][..]),
        ] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            located(&shell, &mut cx);
            let owed = scroll(&shell, &mut cx);
            let (over, _) = points(&shell, &mut cx);
            for &touch_phase in phases {
                cx.simulate_event(ScrollEvent {
                    position: over,
                    delta,
                    modifiers: Modifiers::none(),
                    touch_phase,
                    source: gpui::ScrollSource::Pointer,
                });
            }
            let moved = scroll(&shell, &mut cx);
            assert!(moved > owed && moved < owed + 217., "{view} {owed} {moved}");
            serve(&shell, &mut cx, 0, "/files", &all());
            assert_eq!(
                scroll(&shell, &mut cx),
                moved,
                "{view} {delta:?} {phases:?}"
            );
            shell.read_with(&cx, |shell, _| {
                let pane = &shell.panes[0].as_ref().unwrap().pane;
                assert_eq!(pane.cursor, DEEP, "{view} the row stays");
            });
            close(&shell, &mut cx);
        }
    }
}

#[gpui::test]
fn a_scrollbar_drag_outlives_the_returned_rows_window(cx: &mut TestAppContext) {
    for view in VIEWS {
        for by in [1., far(view)] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            located(&shell, &mut cx);
            let owed = scroll(&shell, &mut cx);
            let (_, handle) = points(&shell, &mut cx);
            let to = handle + point(px(0.), px(by));
            cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
            let moved = scroll(&shell, &mut cx);
            assert_ne!(moved, owed, "{view} {by} the drag moved the view");
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            serve(&shell, &mut cx, 0, "/files", &all());
            assert_eq!(scroll(&shell, &mut cx), moved, "{view} {by}");
            close(&shell, &mut cx);
        }
    }
}

// A press on the empty track jumps to rows that are not held, so the jump waits for its own window.
#[gpui::test]
fn a_track_press_outlives_the_returned_rows_window(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, _) = open_deep(cx, view, 217.);
        located(&shell, &mut cx);
        let (_, handle) = points(&shell, &mut cx);
        let track = handle + point(px(0.), px(far(view)));
        cx.simulate_mouse_down(track, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(track, MouseButton::Left, Modifiers::none());
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.input.has_jump(), "{view}");
            assert_eq!(host.nav.pending_select, None, "{view}");
            assert_eq!(host.nav.grid_landing, None, "{view}");
        });
        let owed = scroll(&shell, &mut cx);
        serve(&shell, &mut cx, 0, "/files", &all());
        let jumped = (scroll(&shell, &mut cx) - owed) * far(view).signum();
        assert!(jumped > 217., "{view} the jump landed");
        close(&shell, &mut cx);
    }
}

// A right-click that moves nothing leaves the Up alone, refused while the listing is out or taken once it is in.
#[gpui::test]
fn a_still_right_click_keeps_the_returned_row_in_columns(cx: &mut TestAppContext) {
    let inside = format!("/files/{}", name(DEEP));
    for busy in [true, false] {
        let (shell, mut cx, before) = open_deep(cx, "columns", 217.);
        if busy {
            step(&shell, &mut cx, 0, Step::OpenCursor);
            serve(&shell, &mut cx, 0, &inside, &child());
            step(&shell, &mut cx, 0, Step::Up);
            draw(&mut cx);
        } else {
            located(&shell, &mut cx);
        }
        let owed = scroll(&shell, &mut cx);
        let (over, _) = points(&shell, &mut cx);
        cx.simulate_mouse_down(over, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(over, MouseButton::Right, Modifiers::none());
        assert_eq!(scroll(&shell, &mut cx), owed, "busy {busy}");
        let first = shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.busy(), busy);
            assert_eq!(host.nav.pending_select.as_ref(), Some(&inside), "{busy}");
            host.pane.swap.pending.as_ref().map(|pending| pending.first)
        });
        if let Some(first) = first {
            first_pair(&shell, &mut cx, DEEP - first / 2);
        } else {
            serve(&shell, &mut cx, 0, "/files", &all());
        }
        assert_eq!(stood(&shell, &mut cx, 0), before, "busy {busy}");
        close(&shell, &mut cx);
    }
}

// The bar's own frame and grab: Columns keeps them on its active track, List and Grid on the pane.
fn bar(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Frame, Option<Grab>) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let input = match &host.columns {
            Some(columns) if shell.view == crate::window::startup::View::Columns => {
                &columns.scroll[Slot::Active.index()].input
            }
            _ => &host.input,
        };
        (input.frame.expect("a drawn frame"), input.grab)
    })
}

fn lane(frame: Frame, y: f32) -> Point<Pixels> {
    point(
        frame.bounds.right() - px(frame.lane / 2.),
        frame.bounds.top() + px(y),
    )
}

fn still_returning(shell: &Entity<Shell>, cx: &mut VisualTestContext, why: &str) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let inside = format!("/files/{}", name(DEEP));
        assert_eq!(host.nav.pending_select, Some(inside), "{why}");
        assert!(!host.input.has_jump(), "{why} no jump waits");
    });
}

// The row lands between two frames, so the press still meets the bar painted at the folder's top.
#[gpui::test]
fn a_press_before_the_landing_is_painted_keeps_it_in_columns(cx: &mut TestAppContext) {
    for button in [MouseButton::Right, MouseButton::Left] {
        let (shell, mut cx, before) = open_deep(cx, "columns", 217.);
        step(&shell, &mut cx, 0, Step::OpenCursor);
        let inside = format!("/files/{}", name(DEEP));
        serve(&shell, &mut cx, 0, &inside, &child());
        step(&shell, &mut cx, 0, Step::Up);
        let reply = unheld_landing(&shell, &mut cx);
        draw(&mut cx);
        let (frame, _) = bar(&shell, &mut cx);
        assert_eq!(frame.scroll, 0., "the folder is painted at its top");
        let position = lane(frame, Bar::new(frame).handle / 2.);
        let press = MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        };
        // One update holds both, as a frame between them would paint the landing first.
        let (landed, held) = cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(0, reply, window, cx);
                let landed = shell.panes[0].as_ref().unwrap().pane.scroll_y;
                if button == MouseButton::Left {
                    shell.columns_bar_down(0, Slot::Active, &press, window, cx);
                } else {
                    shell.columns_pointer(0, &press, window, cx);
                }
                (landed, shell.panes[0].as_ref().unwrap().pane.scroll_y)
            })
        });
        assert!(landed > 0., "{button:?} the row landed");
        assert_eq!(held, landed, "{button:?}");
        still_returning(&shell, &mut cx, &format!("{button:?}"));
        draw(&mut cx);
        if button == MouseButton::Left {
            assert!(bar(&shell, &mut cx).1.is_some(), "the thumb is held");
            cx.simulate_mouse_move(position, button, Modifiers::none());
            still_returning(&shell, &mut cx, "a still pointer");
        }
        cx.simulate_mouse_up(position, button, Modifiers::none());
        serve(&shell, &mut cx, 0, "/files", &all());
        assert_eq!(stood(&shell, &mut cx, 0), before, "{button:?}");
        close(&shell, &mut cx);
    }
}

// A viewport of 863 px, whose thumb maps the deep row's scroll back with an f32 rounding.
fn tall(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let short = 863. - bar(shell, cx).0.viewport();
    let window = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(size(window.width, window.height + px(short)));
    super::stand(shell, cx, 0, DEEP, 217.);
}

// The thumb's place maps back to the scroll in f32, so a press must not take the rounding for a jump.
#[gpui::test]
fn a_still_thumb_press_keeps_the_returned_row(cx: &mut TestAppContext) {
    for view in VIEWS {
        for drag in [false, true] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            tall(&shell, &mut cx);
            let before = stood(&shell, &mut cx, 0);
            located(&shell, &mut cx);
            let (frame, _) = bar(&shell, &mut cx);
            let thumb = Bar::new(frame);
            let mut y = thumb.offset + thumb.handle / 2.;
            if view == "columns" {
                let track = (frame.viewport(), frame.row, frame.content, frame.scroll);
                assert_eq!(track, (863., 31., 31007., 18414.));
                y = 525.;
                let back = thumb.position(frame, y - (y - thumb.offset));
                assert_ne!(back, frame.scroll, "this geometry rounds");
            }
            let at = lane(frame, y);
            let owed = scroll(&shell, &mut cx);
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            assert!(bar(&shell, &mut cx).1.is_some(), "{view} the thumb is held");
            cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            assert_eq!(scroll(&shell, &mut cx), owed, "{view}");
            still_returning(&shell, &mut cx, view);
            let to = at + point(px(0.), px(if drag { 1. } else { 0. }));
            if drag {
                cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
                assert!(scroll(&shell, &mut cx) > owed, "{view} the drag took over");
                shell.read_with(&cx, |shell, _| {
                    let nav = &shell.panes[0].as_ref().unwrap().nav;
                    assert_eq!(nav.pending_select, None, "{view}");
                    assert_eq!((nav.landing, nav.grid_landing), (None, None), "{view}");
                });
            }
            let moved = scroll(&shell, &mut cx);
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            serve(&shell, &mut cx, 0, "/files", &all());
            if drag {
                assert_eq!(scroll(&shell, &mut cx), moved, "{view}");
            } else {
                assert_eq!(stood(&shell, &mut cx, 0), before, "{view}");
            }
            close(&shell, &mut cx);
        }
    }
}

// Another file's selection is no part of the Up, so a scroll leaves it armed.
#[gpui::test]
fn a_scroll_keeps_an_independent_selection(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open_deep(cx, "list", 217.);
    located(&shell, &mut cx);
    let target = format!("/files/{}", name(7));
    shell.update(&mut cx, |shell, _| {
        let nav = &mut shell.panes[0].as_mut().unwrap().nav;
        nav.pending_select = Some(target.clone());
        nav.user_scrolled();
        assert_eq!(nav.pending_select, Some(target));
    });
    close(&shell, &mut cx);
}

// The window that would have held the row is refused, so a later one must not move the Grid to the old line.
#[gpui::test]
fn a_refused_window_ends_the_line_it_would_have_drawn(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, _) = open_deep(cx, view, 217.);
        located(&shell, &mut cx);
        let refused = BackendEvent::Refused {
            operation: "window".into(),
            path: "/files".into(),
            message: "refused".into(),
            mode: 0,
        };
        receive(&shell, &mut cx, 0, refused);
        shell.read_with(&cx, |shell, _| {
            let nav = &shell.panes[0].as_ref().unwrap().nav;
            assert_eq!(nav.pending_select, None, "{view}");
            assert_eq!(nav.landing, None, "{view}");
            assert_eq!(nav.grid_landing, None, "{view}");
        });
        close(&shell, &mut cx);
    }
}
