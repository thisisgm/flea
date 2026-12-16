use super::Replay;
use crate::{
    columns::geometry::Slot as Track,
    state::Shell,
    window::dispatch::test_shell::{land, open_root_with},
};
use flea::protocol::RowFacts;
use gpui::{
    point, px, size, App, Entity, Global, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, VisualTestContext,
};
use std::{cell::Cell, time::Duration};

pub(crate) enum Slot {
    Chrome,
    Rail,
    Footer,
    Pane,
}

#[derive(Default)]
struct Renders(Cell<[usize; 4]>);
impl Global for Renders {}

pub(crate) fn built(slot: Slot, cx: &App) {
    if let Some(probe) = cx.try_global::<Renders>() {
        let mut counts = probe.0.get();
        counts[slot as usize] += 1;
        probe.0.set(counts);
    }
}

fn mounted<'a>(
    cx: &'a mut TestAppContext,
    view: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.update(|cx| cx.set_global(Renders::default()));
    let settings = format!(r#""view":"{view}","keys":"default","preview":{{"column":false}}"#);
    let (shell, cx) = open_root_with(cx, &settings, None);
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
    frame(cx);
    (shell, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.simulate_frame_request(Default::default());
    cx.run_until_parked();
}

fn counts(cx: &mut VisualTestContext) -> [usize; 3] {
    cx.update(|_, cx| {
        let [chrome, rail, footer, _] = cx.global::<Renders>().0.get();
        [chrome, rail, footer]
    })
}

fn pane_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| cx.global::<Renders>().0.get()[Slot::Pane as usize])
}

fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -1.)),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
}

fn list_frame(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> crate::input::Frame {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.drawn.unwrap().frame
    })
}

#[gpui::test]
fn smooth_cached_chrome_stays_idle_through_list_wheel_and_hover(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list");
    let before = counts(cx);
    assert!(before.into_iter().all(|count| count > 0), "{before:?}");
    let initial = list_frame(&shell, cx);
    for index in 0..10 {
        let at = point(
            initial.bounds.left() + px(90.),
            initial.bounds.top() + px((index % 6 + 2) as f32 * initial.row),
        );
        cx.simulate_mouse_move(at, None, Modifiers::none());
        frame(cx);
        let scroll = list_frame(&shell, cx).scroll;
        wheel(cx, at);
        frame(cx);
        assert!(
            list_frame(&shell, cx).scroll > scroll,
            "wheel step {index} did not repaint the scrolled list"
        );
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

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_footer_counts_change(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list");
    let painted_counts = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
            (
                footer.painted.get("counts").unwrap().text,
                footer.counts.clone(),
            )
        })
    };
    let (before, _) = painted_counts(cx);
    let before_renders = counts(cx);
    let at = list_frame(&shell, cx).bounds.center();
    cx.update(|_, cx| {
        shell.update(cx, |shell, _| {
            shell.panes[0].as_mut().unwrap().selected = vec![0, 1];
        });
    });
    wheel(cx, at);
    frame(cx);
    assert!(shell.read_with(cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    let (painted, expected) = painted_counts(cx);
    assert_ne!(painted, before);
    assert_eq!(painted, expected);
    assert!(counts(cx)[Slot::Footer as usize] > before_renders[Slot::Footer as usize]);
}

#[gpui::test]
fn smooth_columns_rehover_and_scrollbar_fade_replay_static_slots(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "columns");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            crate::window::columns_tests::host::settle(shell, window, cx);
        })
    });
    frame(cx);
    let column = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let input = &columns.scroll[Track::Active.index()].input;
            (
                input.drawn.unwrap(),
                columns.hover.as_ref().map(|hover| hover.index),
                columns.painters.rest_retried,
                input.opacity(cx.background_executor().now(), cx.reduce_motion()),
            )
        })
    };
    let (drawn, _, _, _) = column(cx);
    let at = point(
        drawn.frame.bounds.left() + px(90.),
        drawn.frame.bounds.top() + px(2.5 * drawn.frame.row),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    frame(cx);
    let (_, before_hover, _, _) = column(cx);
    let before_hover = before_hover.expect("pointer rests over an active row");
    let before = counts(cx);
    let before_pane = pane_frames(cx);

    wheel(cx, at);
    let (scrolled, hover_on_scroll, retry, _) = column(cx);
    assert!(scrolled.frame.scroll > drawn.frame.scroll && scrolled.shown);
    assert_eq!(hover_on_scroll, Some(before_hover));
    assert!(retry.is_some(), "scroll paint must queue a rehover retry");
    assert_eq!(counts(cx), before);
    assert!(pane_frames(cx) > before_pane);

    let before_retry = pane_frames(cx);
    frame(cx);
    let (_, hovered, retry, _) = column(cx);
    assert!(retry.is_none(), "catch-up frame consumes the painted lag");
    assert!(hovered.unwrap() > before_hover);
    assert_eq!(counts(cx), before);
    assert!(pane_frames(cx) > before_retry);

    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.executor().advance_clock(Duration::from_secs(2));
    frame(cx);
    // Start near the fade deadline after the neighboring tracks and wheel have settled.
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let now = cx.background_executor().now();
            let columns = shell.panes[0].as_mut().unwrap().columns.as_mut().unwrap();
            assert!(
                columns.area.next_deadline().is_none(),
                "column landing still pending"
            );
            columns.scroll[Track::Active.index()]
                .input
                .moved(now - Duration::from_millis(900));
            shell.notify_pane_motion(0, cx);
        })
    });
    frame(cx);
    assert!(column(cx).0.shown);
    let before = counts(cx);
    assert!(before.into_iter().all(|count| count > 0));
    let mut previous = pane_frames(cx);
    for (elapsed, opacity) in [(100, 1.), (150, 0.5), (75, 0.25), (75, 0.)] {
        cx.executor().advance_clock(Duration::from_millis(elapsed));
        frame(cx);
        let (drawn, _, _, actual) = column(cx);
        assert!(!drawn.shown);
        assert!((actual - opacity).abs() < 0.01, "opacity {actual}");
        let painted = pane_frames(cx);
        assert!(painted > previous, "fade tick did not repaint the pane");
        previous = painted;
        let motion = shell.read_with(cx, |shell, _| shell.slots.motion.replay == Replay::Motion);
        assert!(motion, "fade opacity {opacity} must use pane motion");
        assert_eq!(counts(cx), before, "fade opacity {opacity}");
    }
}

#[gpui::test]
fn cached_slots_survive_menu_close_before_pane_motion(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list");
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.background_executor.advance_clock(Duration::from_secs(2));
    frame(cx);
    let initial = counts(cx);
    assert!(initial.into_iter().all(|count| count > 0), "{initial:?}");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_menu(0, Some(0), (40., 100.), window, cx);
            let id = shell.menu.captured.as_ref().expect("menu snapshot").id;
            for response in [
                format!(
                    r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[16384]}}"#
                ),
                format!(
                    r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[]}}"#
                ),
            ] {
                shell.receive(0, crate::backend::Event::Producer(response), window, cx);
            }
            assert!(shell.menu_opened());
        })
    });
    let open_settle = Duration::from_millis(flea::ui_logic_status_feedback::OPEN_MS + 20);
    let close_fade = crate::g2::context_menus::menu::fade::CLOSE;
    cx.background_executor.advance_clock(open_settle);
    crate::g2::context_menus::element::PAINTED.with(|painted| painted.borrow_mut().clear());
    frame(cx);
    crate::g2::context_menus::element::PAINTED.with(|painted| {
        assert!(!painted.borrow().is_empty(), "menu card must paint");
    });
    // Closing starts the close fade; a midpoint frame settles Shell while the closing card stays mounted.
    cx.simulate_keystrokes("escape");
    frame(cx);
    cx.background_executor.advance_clock(close_fade / 2);
    crate::g2::context_menus::element::PAINTED.with(|painted| painted.borrow_mut().clear());
    frame(cx);
    crate::g2::context_menus::element::PAINTED.with(|painted| {
        assert!(
            !painted.borrow().is_empty(),
            "closing card must still paint mid-fade"
        );
    });
    let fading = counts(cx);
    assert!(fading.into_iter().zip(initial).all(|(new, old)| new > old));
    // Once the fade ends, Root redraws without the card while Shell stays clean and cached.
    let draws_before_end = shell.read_with(cx, |shell, _| shell.presentation.activity.draws);
    crate::g2::context_menus::element::PAINTED.with(|painted| painted.borrow_mut().clear());
    cx.background_executor.advance_clock(close_fade);
    frame(cx);
    frame(cx);
    assert!(
        shell.read_with(cx, |shell, _| shell.presentation.activity.draws) > draws_before_end,
        "Root must draw when the closing menu fade finishes"
    );
    crate::g2::context_menus::element::PAINTED.with(|painted| {
        assert!(painted.borrow().is_empty(), "closing card must unmount");
    });
    assert_eq!(
        counts(cx),
        fading,
        "Shell must replay its cache as the card unmounts"
    );
    let initial_frame = list_frame(&shell, cx);
    let at = point(
        initial_frame.bounds.left() + px(90.),
        initial_frame.bounds.top() + px(2.5 * initial_frame.row),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    wheel(cx, at);
    frame(cx);
    let after_first = counts(cx);
    assert!(list_frame(&shell, cx).scroll > initial_frame.scroll);
    assert!(
        after_first
            .into_iter()
            .zip(fading)
            .all(|(new, old)| new > old),
        "stale child caches must rebuild instead of replaying across Shell's cached frame"
    );
    let first_scroll = list_frame(&shell, cx).scroll;
    wheel(cx, at);
    frame(cx);
    assert!(list_frame(&shell, cx).scroll > first_scroll);
    assert_eq!(
        counts(cx),
        after_first,
        "rebuilt slots must replay on the next motion frame"
    );
    assert!(shell.read_with(cx, |shell, _| shell.slots.motion.replay == Replay::Motion));
}

#[path = "motion_slot_refresh_tests.rs"]
mod slot_refresh;
