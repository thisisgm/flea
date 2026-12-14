use crate::window::dispatch::test_shell::{land, open_root_with};
use flea::protocol::RowFacts;
use gpui::{point, px, size, App, Global, Modifiers, ScrollDelta, ScrollWheelEvent, TouchPhase};
use std::cell::Cell;

pub(crate) enum Slot {
    Chrome,
    Rail,
    Footer,
}

#[derive(Default)]
struct Renders(Cell<[usize; 3]>);
impl Global for Renders {}

pub(crate) fn built(slot: Slot, cx: &App) {
    if let Some(probe) = cx.try_global::<Renders>() {
        let mut counts = probe.0.get();
        counts[slot as usize] += 1;
        probe.0.set(counts);
    }
}

#[gpui::test]
fn smooth_cached_chrome_stays_idle_through_list_wheel_and_hover(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| cx.set_global(Renders::default()));
    let (shell, cx) = open_root_with(cx, r#""view":"list","keys":"default""#, None);
    cx.simulate_resize(size(px(1200.), px(680.)));
    cx.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(true);
    });
    land(
        &shell,
        cx,
        "/files",
        (0..120)
            .map(|i| RowFacts {
                name: format!("row-{i}"),
                ..Default::default()
            })
            .collect(),
        120,
    );
    cx.run_until_parked();
    let counts =
        |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| cx.global::<Renders>().0.get());
    let before = counts(cx);
    assert!(before.into_iter().all(|count| count > 0), "{before:?}");
    let frame = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.frame.unwrap()
    });
    for index in 0..10 {
        let at = point(
            frame.bounds.left() + px(90.),
            frame.bounds.top() + px((index % 6 + 2) as f32 * frame.row),
        );
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_event(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0., -1.)),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();
    }
    let after = counts(cx);
    let scroll = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.scroll_y
    });
    assert!(scroll > 0., "wheel events must scroll the mounted list");
    assert_eq!(
        after, before,
        "static slots must replay during wheel and hover"
    );

    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0].as_mut().unwrap().selected = vec![0];
            cx.notify();
        })
    });
    cx.run_until_parked();
    let selected = counts(cx);
    assert!(selected[Slot::Footer as usize] > after[Slot::Footer as usize]);
    cx.simulate_resize(size(px(1110.), px(700.)));
    cx.run_until_parked();
    let resized = counts(cx);
    assert!(resized
        .into_iter()
        .zip(selected)
        .all(|(new, old)| new > old));
    cx.update(|window, cx| {
        cx.set_global(crate::palette::Theme {
            foreground: crate::palette::Theme::default().accent,
            ..Default::default()
        });
        window.refresh();
    });
    cx.run_until_parked();
    let themed = counts(cx);
    assert!(themed.into_iter().zip(resized).all(|(new, old)| new > old));

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell
                .step(
                    0,
                    crate::window::navigate::Step::Open("/other".into()),
                    window,
                    cx
                )
                .unwrap());
        })
    });
    land(
        &shell,
        cx,
        "/other",
        vec![RowFacts {
            name: "next".into(),
            ..Default::default()
        }],
        121,
    );
    cx.run_until_parked();
    let navigated = counts(cx);
    assert!(navigated
        .into_iter()
        .zip(themed)
        .all(|(new, old)| new > old));
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.path_labels[0].as_ref(), "/other")
    });
}
