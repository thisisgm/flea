//! Quick Look's fixed-row bodies follow wheel lines and preserve touchpad travel.
use super::super::preview_tests;
use crate::g2::quick_look_overlay::{look, Body, Subject};
use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
use gpui::{point, px, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};

#[gpui::test]
fn quick_look_compare_wheel_moves_by_diff_rows(cx: &mut TestAppContext) {
    use super::super::compare_tests;
    use crate::g2::quick_look_overlay::look::DIFF_LINE;

    let (shell, mut cx, mut requests) = preview_tests::opened(cx);
    compare_tests::pair(&shell, &mut cx);
    let patch = format!(
        "--- /files/notes-a.txt\n+++ /files/notes-b.txt\n@@ -1,101 +1,101 @@\n-old\n+new\n{}",
        " context\n".repeat(100)
    );
    compare_tests::compare(&shell, &mut cx, &mut requests, "diff", &patch);
    preview_tests::draw(&mut cx);
    let at = cx.debug_bounds("pv1-card").unwrap().center();
    let scroll_y = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let host = shell.read(cx).quick_look.as_ref().unwrap();
            host.view.read(cx).scroll.y
        })
    };
    assert_eq!(scroll_y(&cx), 0.);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    let after_notch = 3. * f64::from(DIFF_LINE);
    assert_eq!(scroll_y(&cx), after_notch);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-7.5))),
        ..Default::default()
    });
    assert_eq!(scroll_y(&cx), after_notch + 6.25);
}

#[gpui::test]
fn quick_look_text_wheel_moves_by_text_rows(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = preview_tests::opened(cx);
    let look = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.quick_look_host(0, window, cx).view.clone()
        })
    });
    look.update(&mut cx, |look, cx| {
        look.open(
            Subject {
                hidden: false,
                name: "notes.txt".into(),
                icon: "text-plain".into(),
                mode: 0o100644,
                state: State::Text,
                shape: Shape::unknown(State::Text),
                body: Body::Text {
                    lines: (0..120).map(|n| format!("Text row {n}")).collect(),
                    count: "120 lines".into(),
                },
            },
            true,
            cx,
        );
    });
    preview_tests::draw(&mut cx);

    let at = cx.debug_bounds("pv1-card").unwrap().center();
    let scroll_y = |cx: &VisualTestContext| cx.read(|cx| look.read(cx).scroll.y);
    assert_eq!(scroll_y(&cx), 0.);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    let after_notch = scroll_y(&cx);
    assert_eq!(
        after_notch,
        3. * f64::from(look::TEXT_LINE),
        "text wheel detent"
    );
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-7.5))),
        ..Default::default()
    });
    assert_eq!(scroll_y(&cx) - after_notch, 6.25, "text touchpad");
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -3.)),
        modifiers: gpui::Modifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(
        scroll_y(&cx),
        2. * after_notch + 6.25,
        "Ctrl+wheel scrolls text"
    );
}
