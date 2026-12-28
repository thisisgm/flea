//! Reflow coverage follows the post-layout rows, including a narrower or taller listing body.
use super::*;
use crate::g2::picker_portal::pointer_tests::{notch, thumb};
use crate::{g2::quick_look_overlay::scroller::overlay::Owner, grid::Shown};
use gpui::MouseButton;

fn resize(f: &mut Fixture, width: f32, height: f32) {
    f.cx.simulate_resize(gpui::size(px(width), px(height)));
    draw(f);
}

fn narrow_bottom(cx: &mut TestAppContext, filtered: bool) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = open_folder(cx, &names, true);
    resize(&mut f, 1280., 800.);
    assert_eq!(thumb(&mut f), "largest");
    changed(&mut f);
    if filtered {
        begin(&mut f, "file-");
        draw(&mut f);
    }
    drag_scrollbar(&mut f, true);
    let before = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    if filtered {
        let matches: Vec<_> = (0..names.len()).collect();
        filter_rows(&mut f, "file-", names.len(), &matches, 2);
    }
    drain_windows(&mut f, before, &names, 2);
    let old = assert_drawn_rows(&mut f, &names);
    assert_eq!(old, [996, 997, 998, 999]);

    let before = f.listing.sent().len();
    resize(&mut f, 1279., 800.);
    resize(&mut f, 1280., 800.);
    assert!(
        window_lines(&f, before).is_empty(),
        "covered resize sends zero requests"
    );

    resize(&mut f, 560., 800.);
    assert_eq!(drawn_indices(&mut f), [332, 333, 334]);
    drain_windows(&mut f, before, &names, 2);
    assert_eq!(assert_drawn_rows(&mut f, &names), [332, 333, 334]);
}

#[gpui::test]
fn r14_narrow_plain_grid_refills_at_same_height(cx: &mut TestAppContext) {
    narrow_bottom(cx, false);
}

#[gpui::test]
fn r14_narrow_filtered_grid_refills_at_same_height(cx: &mut TestAppContext) {
    narrow_bottom(cx, true);
}

fn drag_grid_to_middle(f: &mut Fixture) {
    let (lane, fraction) = f.update(|p, cx| {
        p.browse.listing.update(cx, |view, _| {
            let layout = view.grid_view().layout(Shown::Only(view.shown().unwrap()));
            let scroll = layout.row_top(11) + 8.;
            (
                view.overlay().vertical_lane().unwrap().bounds,
                scroll / layout.max_scroll(),
            )
        })
    });
    f.cx.simulate_mouse_move(lane.center(), None, Modifiers::none());
    draw(f);
    let bar = f.update(|p, cx| {
        p.browse
            .listing
            .update(cx, |v, _| v.overlay().painted_lane().unwrap())
    });
    let from = bar.knob.center();
    let travel = bar.lane.size.height - bar.knob.size.height;
    let to = point(
        from.x,
        bar.lane.top() + bar.knob.size.height * 0.5 + travel * fraction,
    );
    f.cx.simulate_mouse_move(from, None, Modifiers::none());
    f.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    f.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
}

fn reflow_after_disjoint_drag(cx: &mut TestAppContext, zoom: bool) {
    let hits: Vec<_> = (0..400).chain([999]).collect();
    let (mut f, names) = sparse(cx, true, &hits, true);
    let rail = f32::from(f.cx.debug_bounds("picker-rail").unwrap().size.width);
    let before = f.listing.sent().len();
    f.update(|p, cx| {
        p.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::MEDIUM);
        });
    });
    resize(&mut f, rail + 908., 520.);
    drain_windows(&mut f, before, &names, 2);
    let before = f.listing.sent().len();
    drag_grid_to_middle(&mut f);
    assert!(drain_windows(&mut f, before, &names, 2) > 0);
    let old = assert_drawn_rows(&mut f, &names);
    assert!(old[0] > 0 && old[0] < 400);
    let held = f.update(|p, cx| p.browse.listing.read(cx).listing().held());
    assert!(!held.indexed(), "disjoint drag lands a contiguous slice");

    let before = f.listing.sent().len();
    if zoom {
        notch(&mut f, 6., true);
        assert_eq!(thumb(&mut f), "xlarge");
        draw(&mut f);
    } else {
        resize(&mut f, rail + 800., 520.);
    }
    assert!(
        drawn_indices(&mut f)
            .iter()
            .any(|&index| held.row(index).is_none()),
        "reflow must expose a previously unheld match"
    );
    drain_windows(&mut f, before, &names, 2);
    assert_drawn_rows(&mut f, &names);
}

#[gpui::test]
fn r14_grid_width_after_disjoint_drag_refills(cx: &mut TestAppContext) {
    reflow_after_disjoint_drag(cx, false);
}

#[gpui::test]
fn r14_grid_zoom_in_after_disjoint_drag_refills(cx: &mut TestAppContext) {
    reflow_after_disjoint_drag(cx, true);
}

fn list_height_and_row(f: &mut Fixture) -> (f32, f32) {
    f.update(|p, cx| {
        let view = p.browse.listing.read(cx);
        let list = view.drawn();
        (
            f32::from(list.drawn.bounds.size.height),
            list.file_metrics().row,
        )
    })
}

#[gpui::test]
fn r14_escape_refills_new_bottom_list_row(cx: &mut TestAppContext) {
    let hits: Vec<_> = (0..400).chain([999]).collect();
    let (mut f, names) = sparse(cx, false, &hits, true);
    let before = f.listing.sent().len();
    resize(&mut f, 908., 520.);
    let (body, row) = list_height_and_row(&mut f);
    let aligned = (body / row).ceil() * row - 1.;
    resize(&mut f, 908., 520. + aligned - body);
    drain_windows(&mut f, before, &names, 2);
    let before = f.listing.sent().len();
    drag_scrollbar_to_top(&mut f);
    assert!(drain_windows(&mut f, before, &names, 2) > 0);
    let old = assert_drawn_rows(&mut f, &names);
    assert_eq!(old.first(), Some(&0));
    let held = f.update(|p, cx| p.browse.listing.read(cx).listing().held());
    assert!(
        held.row(old.len()).is_none(),
        "only the visible prefix was loaded"
    );

    let before = f.listing.sent().len();
    let (old_height, _) = list_height_and_row(&mut f);
    keys(&mut f, "escape");
    draw(&mut f);
    assert!(f.read(|p| p.find.owner.query().is_empty()));
    assert!(list_height_and_row(&mut f).0 > old_height);
    assert!(
        drawn_indices(&mut f).len() > old.len(),
        "Escape exposes another row"
    );
    drain_windows(&mut f, before, &names, 2);
    assert_drawn_rows(&mut f, &names);
}
