//! The path suggestion popup under a resting pointer follows Highlight on hover: off, the cursor stays with the keys.
use crate::list::hover_wash::HoverWash;
use crate::path::{
    rank,
    view::{Inputs, Out, PathView},
    Answer, Jumped,
};
use gpui::{
    div, point, prelude::*, px, size, AppContext, Context, Entity, EntityInputHandler, Modifiers,
    MouseButton, Render, Subscription, TestAppContext, VisualTestContext, Window,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

// The field mounted 280 by 26 at (80, 20) in a 700 by 360 window, room for the popup below it.
struct Host(Entity<PathView>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .absolute()
                .left(px(80.))
                .top(px(20.))
                .w(px(280.))
                .h(px(26.))
                .child(self.0.clone()),
        )
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

// The last jump request the field sent, which its answer must carry.
fn jump_id(events: &RefCell<Vec<Out>>) -> u64 {
    events
        .borrow()
        .iter()
        .rev()
        .find_map(|event| match event {
            Out::Send { line, .. } if crate::path::is_jump_line(line) => {
                flea::json::field_usize(line, "id").map(|id| id as u64)
            }
            _ => None,
        })
        .expect("the field asked for suggestions")
}

fn answer(view: &Entity<PathView>, cx: &mut VisualTestContext, id: u64, paths: &[String]) {
    view.update_in(cx, |view, window, cx| {
        let jumped = Jumped {
            id,
            favourites: paths.to_vec(),
            ..Default::default()
        };
        view.receive(Answer::Jumped(jumped), window, cx);
    });
    cx.run_until_parked();
}

// A window point on the popup's row, found from the popup the last frame painted.
fn row_point(view: &Entity<PathView>, cx: &mut VisualTestContext, row: usize) -> (f32, f32) {
    view.read_with(cx, |view, _| {
        let popup = view.paint.borrow().popup.expect("the popup is drawn");
        let x = popup.x + popup.width / 2.;
        let ys: Vec<f32> = (0..popup.height as i32)
            .map(|dy| popup.y + dy as f32)
            .filter(|&y| popup.row_at(x, y, view.scroll, view.jump.entries.len()) == Some(row))
            .collect();
        let (first, last) = (ys.first().expect("the row is drawn"), ys.last().unwrap());
        (x, (first + last) / 2.)
    })
}

// The field opened over three suggestions, drawn once; the log holds every event the field sent.
fn popup(
    cx: &mut TestAppContext,
) -> (
    Entity<PathView>,
    Rc<RefCell<Vec<Out>>>,
    Subscription,
    VisualTestContext,
) {
    let (host, mut cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| {
            PathView::new(
                Arc::new(crate::test_catalogs::english()),
                Box::new(rank::Jump::default()),
                cx,
            )
        }))
    });
    cx.simulate_resize(size(px(700.), px(360.)));
    let view = host.read_with(&cx, |host, _| host.0.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, out: &Out, _| {
            log.borrow_mut().push(out.clone())
        })
    });
    view.update_in(&mut cx, |view, window, cx| {
        view.sync(
            Inputs {
                paths: ["/test".into(), Default::default()],
                home: "/test".into(),
                ..Default::default()
            },
            cx,
        );
        view.open(window, cx);
    });
    cx.run_until_parked_with_frame();
    let paths: Vec<String> = ["a", "b", "c"]
        .iter()
        .map(|end| format!("/test/Projects-{end}"))
        .collect();
    answer(&view, &mut cx, jump_id(&events), &paths);
    view.update(&mut cx, |view, cx| view.history_read(Vec::new(), cx));
    answer(&view, &mut cx, jump_id(&events), &paths);
    view.update_in(&mut cx, |view, window, cx| {
        view.replace_text_in_range(None, "pro", window, cx)
    });
    draw(&mut cx);
    assert_eq!(view.read_with(&cx, |view, _| view.jump.entries.len()), 3);
    (view, events, subscription, cx)
}

#[gpui::test]
fn highlight_hover_governs_the_path_suggestion_cursor(cx: &mut TestAppContext) {
    let (view, _events, _subscription, mut cx) = popup(cx);
    // The popup has drawn its first frame and seen the pointer once, so the next move is real travel.
    view.update(&mut cx, |view, _| view.pointer.settling = false);
    let cursor = view.read_with(&cx, |view, _| view.jump.cursor);
    let (x, y) = row_point(&view, &mut cx, 2);
    cx.simulate_mouse_move(point(px(x - 6.), px(y)), None, Modifiers::none());
    for (on, nudge) in [(false, 0.), (true, 4.)] {
        cx.update(|_, cx| cx.set_global(HoverWash(on)));
        cx.simulate_mouse_move(point(px(x + nudge), px(y)), None, Modifiers::none());
        draw(&mut cx);
        let now = view.read_with(&cx, |view, _| view.jump.cursor);
        if on {
            assert_eq!(
                now,
                Some(2),
                "on, the suggestion under the pointer takes the cursor"
            );
        } else {
            assert_eq!(
                now, cursor,
                "off, a resting pointer leaves the suggestion cursor"
            );
        }
    }
}

// A key pressed between press and release hides the hover, but the release on the same row still chooses it.
#[gpui::test]
fn a_key_mid_click_keeps_the_suggestion_release(cx: &mut TestAppContext) {
    let (view, events, _subscription, mut cx) = popup(cx);
    let (x, y) = row_point(&view, &mut cx, 1);
    let at = point(px(x), px(y));
    let path = view.read_with(&cx, |view, _| view.jump.entries[1].path.clone());
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("f12");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let opened = events
        .borrow()
        .iter()
        .any(|event| matches!(event, Out::Open { path: open, .. } if *open == path));
    assert!(opened, "the release opens {path}");
}

#[gpui::test]
fn non_left_presses_dismiss_the_address_popup_without_choosing(cx: &mut TestAppContext) {
    for button in [MouseButton::Middle, MouseButton::Right] {
        let (view, events, _subscription, mut cx) = popup(cx);
        let (x, y) = row_point(&view, &mut cx, 1);
        let at = point(px(x), px(y));
        cx.simulate_mouse_down(at, button, Modifiers::none());
        assert!(view.read_with(&cx, |view, _| !view.jump.shown()));
        cx.simulate_mouse_up(at, button, Modifiers::none());
        cx.run_until_parked();
        let events = events.borrow();
        assert!(events.iter().any(|out| matches!(out, Out::Closed)));
        assert!(!events.iter().any(|out| matches!(out, Out::Open { .. })));
    }
}

#[gpui::test]
fn page_scroll_suggestions_use_the_popup_inner_height(cx: &mut TestAppContext) {
    let (view, _events, _subscription, mut cx) = popup(cx);
    let mut moved = Vec::new();
    let mut expected = Vec::new();
    for height in [360., 620.] {
        cx.simulate_resize(size(px(700.), px(height)));
        view.update(&mut cx, |view, cx| {
            view.jump.entries = (0..150)
                .map(|row| {
                    let text = format!("/test/Projects-{row}");
                    crate::path::suggestions::Suggestion {
                        path: text.clone(),
                        text,
                        ..Default::default()
                    }
                })
                .collect();
            view.jump.cursor = Some(0);
            view.scroll = 0.;
            view.wheel = 0.;
            cx.notify();
        });
        draw(&mut cx);
        let (popup, window_height) = cx.update(|window, cx| {
            (
                view.read(cx).paint.borrow().popup.unwrap(),
                window.viewport_size().height,
            )
        });
        assert!(popup.inner < f32::from(window_height));
        let (x, y) = row_point(&view, &mut cx, 0);
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(x), px(y)),
            delta: gpui::ScrollDelta::Pages(point(0., -1.)),
            ..Default::default()
        });
        moved.push(view.read_with(&cx, |view, _| view.jump.cursor.unwrap()));
        expected.push((popup.inner / popup.scale.row) as usize);
    }
    assert_eq!(moved, expected);
}
