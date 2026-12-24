//! A refused drag is a tap only inside the 10 px slop, so past it single-click open never opens the pressed item (#534).
use super::guard_tests::{press, release, travel, GUARDED, PLAIN};
use super::mounted_tests::Root;
use super::vf3_spring_cases::{hit, mount};
use super::vf3_tests::open;
use crate::{list::bench, window::startup::View};
use gpui::{point, px, VisualTestContext};
use std::cell::RefCell;

thread_local! {
    static OPENED: RefCell<usize> = const { RefCell::new(0) };
}

fn record(_: &[String]) -> crate::g2::open_with_properties::lane::Exit {
    OPENED.with(|count| *count.borrow_mut() += 1);
    (Some(0), String::new())
}

/// Whether a press on `row` that moves through `route` and is released at its end opened that row.
fn opens(view: View, mode: &str, row: usize, route: &[(f32, f32)]) -> bool {
    let root = Root::new("guard-slop");
    let mut cx = bench::real_cx();
    let (handle, _lines) = open(&mut cx, root.src());
    let settings = format!(r#"{{"fileDragMode":"{mode}","openMode":"single"}}"#);
    let _right = mount(&mut cx, handle, &root.src(), view, &settings);
    OPENED.with(|count| *count.borrow_mut() = 0);
    handle
        .update(&mut cx, |shell, _, _| shell.opener[0].launch = record)
        .unwrap();
    let from = hit(&mut cx, handle, row);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    press(&mut vcx, from, PLAIN);
    let mut last = from;
    for (x, y) in route {
        last = from + point(px(*x), px(*y));
        travel(&mut vcx, last, PLAIN);
    }
    release(&mut vcx, last, PLAIN);
    let entered = handle
        .read_with(&vcx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.place() != root.src()
        })
        .unwrap();
    entered || OPENED.with(|count| *count.borrow() > 0)
}

const AWAY: [&[(f32, f32)]; 5] = [
    &[(40., 0.)],
    &[(40., 0.), (0., 0.)],
    &[(3., 0.), (40., 0.), (3., 0.)],
    &[(300., 0.), (0., 0.)],
    &[(0., 10.), (0., 0.)],
];

#[test]
fn a_refused_drag_past_the_slop_opens_nothing_in_grid() {
    for mode in ["normal", GUARDED[0], GUARDED[1]] {
        for row in [0, 1] {
            for route in AWAY {
                assert!(
                    !opens(View::Grid, mode, row, route),
                    "{mode}, row {row}, {route:?}"
                );
            }
        }
    }
}

#[test]
fn a_refused_drag_past_the_slop_opens_nothing_in_list_and_columns() {
    for view in [View::List, View::Columns] {
        for mode in GUARDED {
            for route in AWAY {
                assert!(!opens(view, mode, 0, route), "{view:?}, {mode}, {route:?}");
            }
        }
    }
}

#[test]
fn a_refused_drag_inside_the_slop_still_opens_its_item() {
    for view in [View::List, View::Columns, View::Grid] {
        for mode in GUARDED {
            for row in [0, 1] {
                for route in [&[(3., 0.)][..], &[(9., 0.)], &[(5., 0.), (0., 0.)]] {
                    assert!(
                        opens(view, mode, row, route),
                        "{view:?}, {mode}, row {row}, {route:?}"
                    );
                }
            }
        }
    }
}
