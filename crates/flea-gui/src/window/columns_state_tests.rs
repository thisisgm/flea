use super::host;
use crate::{
    backend::Event,
    columns::geometry::{Line, Slot, DIVIDER},
};
use flea::protocol::Reply;
use gpui::VisualTestContext;

#[test]
fn empty_active_keeps_the_preview_edge_and_confines_its_hero() {
    for (width, count) in [(800., 2), (1400., 3), (2100., 4), (2700., 5)] {
        let mut cx = host::context();
        let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", width, count);
        host::change(&mut cx, window, |shell, window, cx| {
            shell.receive(
                0,
                Event::Reply(Reply::Listed {
                    path: "/srv/a/b/c".into(),
                    total: 0,
                }),
                window,
                cx,
            );
            shell.receive(
                0,
                Event::Reply(Reply::Rows {
                    start: 0,
                    listing: 4,
                    rows: Vec::new(),
                }),
                window,
                cx,
            );
            host::settle(shell, window, cx);
        });
        host::frame(&mut cx, window);
        let (pane, active) = window
            .update(&mut cx, |shell, window, _| {
                let area = &shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .columns
                    .as_ref()
                    .unwrap()
                    .area;
                let active = area
                    .tracks()
                    .iter()
                    .find(|track| track.slot == Slot::Active)
                    .unwrap();
                assert!(active.divider);
                (shell.geometry(window).panes[0], active.clone())
            })
            .unwrap();
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        let slot = visual
            .debug_bounds("columns-state-slot")
            .expect("the actual state producer mounted");
        let mark = visual
            .debug_bounds("fb1-hero-mark")
            .expect("the hero mark painted");
        assert_eq!(f32::from(slot.origin.x), pane.x + active.x);
        assert_eq!(f32::from(slot.size.width), active.width - DIVIDER);
        assert!((f32::from(mark.center().x - slot.center().x)).abs() < 1.);
        let edge = gpui::point(slot.right(), slot.center().y);
        visual.simulate_mouse_move(edge, None, gpui::Modifiers::none());
        host::change(&mut visual, window, |shell, _, _| {
            let area = &shell.panes[0]
                .as_ref()
                .unwrap()
                .columns
                .as_ref()
                .unwrap()
                .area;
            assert!(area.host.edge.hovered);
            assert_eq!(area.host.edge.at, Line::Preview);
        });
    }
}

#[test]
fn a_new_columns_limit_applies_to_the_open_columns_pane_at_once() {
    let mut cx = host::context();
    let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", 2700., 5);
    host::change(&mut cx, window, host::settle);
    host::frame(&mut cx, window);
    for limit in [2, 4, 3] {
        host::change(&mut cx, window, |shell, window, cx| {
            let patch = flea::jsondoc::parse(&format!(r#"{{"columnsLimit":{limit}}}"#)).unwrap();
            shell.change_settings(patch, window, cx);
            host::settle(shell, window, cx);
        });
        host::frame(&mut cx, window);
        host::change(&mut cx, window, |shell, window, cx| {
            assert_eq!(
                host::call(shell, "columnCount", &[], window, cx)
                    .stdout
                    .trim(),
                limit.to_string(),
                "Settings set the limit to {limit}"
            );
        });
    }
}

#[test]
fn m9_columns_limit_changed_in_settings_relays_the_drawn_columns_live() {
    let mut cx = host::context();
    let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", 2700., 5);
    host::frame(&mut cx, window);
    let count = |cx: &mut gpui::TestAppContext| {
        window
            .update(cx, |shell, _, _| {
                let area = &shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .columns
                    .as_ref()
                    .unwrap()
                    .area;
                (area.limit, area.count())
            })
            .unwrap()
    };
    assert_eq!(count(&mut cx), (Some(5.), 5));
    for (limit, expected) in [(2, 2), (4, 4)] {
        host::change(&mut cx, window, |shell, window, cx| {
            let patch = flea::jsondoc::parse(&format!(r#"{{"columnsLimit":{limit}}}"#)).unwrap();
            shell.change_settings(patch, window, cx);
        });
        host::frame(&mut cx, window);
        assert_eq!(
            count(&mut cx),
            (Some(limit as f64), expected),
            "the Settings limit re-lays the open Columns view without a relaunch"
        );
    }
}

#[test]
fn m9_columns_rows_wear_language_marks_while_lang_marks_is_on() {
    use crate::{columns::geometry::Slot, row::marks::Mark};
    let mut cx = host::context();
    let (window, _requests) = host::open(&mut cx, "/srv/a/b/c");
    host::change(&mut cx, window, |shell, window, cx| {
        host::peek(shell, "/srv/a/b", &[("c", true)], false, window, cx);
        host::peek(
            shell,
            "/srv/a/b/c/d01",
            &[("main.rs", false)],
            false,
            window,
            cx,
        );
    });
    for (patch, language) in [(None, true), (Some(false), false), (Some(true), true)] {
        if let Some(on) = patch {
            host::change(&mut cx, window, |shell, window, cx| {
                let patch = flea::jsondoc::parse(&format!(r#"{{"langMarks":{on}}}"#)).unwrap();
                shell.change_settings(patch, window, cx);
            });
        }
        host::frame(&mut cx, window);
        let mark = window
            .update(&mut cx, |shell, _, _| {
                let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
                let painter = columns.painters.get(Slot::Child).unwrap().borrow();
                painter.prepared(0).unwrap().mark
            })
            .unwrap();
        assert_eq!(
            matches!(mark, Mark::Language(_)),
            language,
            "langMarks {patch:?} drew {mark:?} for main.rs"
        );
    }
}

#[test]
fn wide_columns_confine_the_hero_to_active() {
    for count in [3, 4] {
        let mut cx = host::context();
        let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", 2560., count);
        host::change(&mut cx, window, |shell, window, cx| {
            shell.receive(
                0,
                Event::Reply(Reply::Listed {
                    path: "/srv/a/b/c".into(),
                    total: 0,
                }),
                window,
                cx,
            );
            shell.receive(
                0,
                Event::Reply(Reply::Rows {
                    start: 0,
                    listing: 4,
                    rows: Vec::new(),
                }),
                window,
                cx,
            );
            host::settle(shell, window, cx);
        });
        host::frame(&mut cx, window);
        let (pane, layout) = window
            .update(&mut cx, |shell, window, _| {
                let host = shell.panes[0].as_ref().unwrap();
                (
                    shell.geometry(window).panes[0],
                    host.columns.as_ref().unwrap().area.layout.clone(),
                )
            })
            .unwrap();
        assert_eq!(layout.count, count);
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        let slot = visual
            .debug_bounds("columns-state-slot")
            .expect("the state producer mounted");
        let mark = visual
            .debug_bounds("fb1-hero-mark")
            .expect("the hero mark painted");
        let active = layout.track(Slot::Active).unwrap();
        assert_eq!(f32::from(slot.origin.x), pane.x + active.x);
        assert_eq!(f32::from(slot.size.width), active.width - DIVIDER);
        assert!((f32::from(mark.center().x - slot.center().x)).abs() < 1.);
        assert!(
            f32::from(mark.origin.x) > pane.x + layout.active_x(),
            "the hero stands clear of every drawn column"
        );
    }
}

#[test]
fn a_missing_cursor_window_keeps_the_painted_child_until_its_replacement_answers() {
    use crate::{
        columns::TrackRows,
        list::pane::{Held, Move},
    };
    use std::rc::Rc;

    let mut cx = host::context();
    let (window, _requests) = host::open(&mut cx, "/srv/a/b/c");
    host::change(&mut cx, window, |shell, window, cx| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        let mut rows = pane.held.rows.clone();
        rows.extend((2..320).map(|index| host::row(&format!("row-{index}"), true)));
        pane.held = Rc::new(Held {
            listing: pane.held.listing,
            total: 1000,
            start: 0,
            rows,
        });
        shell.sync_columns(window, cx);
        host::settle(shell, window, cx);
    });
    let frame = |cx: &mut _| {
        host::frame(cx, window);
        window
            .update(cx, |shell, _, _| {
                let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
                let child = columns.painters.get(Slot::Child).unwrap().borrow();
                let drawn = child.drawn.as_ref().unwrap();
                assert!(matches!(drawn.view().rows, TrackRows::Peek(_)));
                let active = columns
                    .area
                    .tracks()
                    .iter()
                    .find(|view| view.slot == Slot::Active)
                    .unwrap();
                (drawn.view().clone(), drawn.bounds, active.divider_x())
            })
            .unwrap()
    };
    let before = frame(&mut cx);
    assert_eq!(before.0.path, "/srv/a/b/c/d01");
    assert!(before.2.is_some());
    let (start, count) = window
        .update(&mut cx, |shell, window, cx| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            assert!(pane.move_cursor(Move::End));
            assert!(pane.held.row(pane.cursor).is_none());
            let request = pane.wanted_window().unwrap();
            shell.sync_columns(window, cx);
            request
        })
        .unwrap();
    assert_eq!(before, frame(&mut cx));
    host::change(&mut cx, window, |shell, window, cx| {
        let rows = (start..(start + count).min(1000))
            .map(|index| host::row(&format!("row-{index}"), true))
            .collect();
        shell.receive(
            0,
            Event::Reply(Reply::Rows {
                start,
                listing: 3,
                rows,
            }),
            window,
            cx,
        );
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.held.row(pane.cursor).unwrap().name, "row-999");
    });
    assert_eq!(before.0.path, frame(&mut cx).0.path);
    host::change(&mut cx, window, |shell, window, cx| {
        host::settle(shell, window, cx)
    });
    let after = frame(&mut cx);
    assert_eq!(after.0.path, "/srv/a/b/c/row-999");
    assert_eq!((after.1, after.2), (before.1, before.2));
}
