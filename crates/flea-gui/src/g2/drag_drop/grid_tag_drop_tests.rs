//! A tagged folder tile hands its dots' line to the drop verb while a drag is over it, and takes it back after.
use super::{grid, tile, Root};
use crate::{
    g2::drag_drop::rail_drop_tests::{hold, hold_keys},
    grid::element::DropKind,
    list::bench,
    pane::Held,
    state::Shell,
};
use flea::ui_logic_rail_places::tags::{tile_mark_reserve, DOT_SIZE};
use gpui::{Modifiers, MouseButton, VisualTestContext, WindowHandle};
use std::rc::Rc;

// The cue the folder tile shows and the dots painted inside its cell, both from one fresh frame.
fn drawn(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> (Option<DropKind>, usize) {
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    handle
        .update(vcx, |shell, window, _| {
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            let state = grid.state.borrow();
            let folder = state.drawn_row(0).expect("the folder tile is drawn");
            let scale = window.scale_factor();
            let dots = window
                .painted_quads()
                .iter()
                .filter(|quad| {
                    let (at, size) = (quad.bounds.origin, quad.bounds.size);
                    (size.width.0 / scale - DOT_SIZE).abs() < 0.01
                        && (size.height.0 / scale - DOT_SIZE).abs() < 0.01
                        && folder.cell.contains(
                            at.x.0 / scale - f32::from(state.bounds.left()),
                            at.y.0 / scale - f32::from(state.bounds.top()),
                        )
                })
                .count();
            (folder.drop, dots)
        })
        .unwrap()
}

#[test]
fn a_tagged_folder_tile_trades_its_dots_for_each_verb_and_restores_them() {
    let root = Root::new("gridtagged");
    let mut cx = bench::real_cx();
    let (handle, _lines) = grid(&mut cx, &root);
    let layout = |cx: &mut gpui::TestAppContext| {
        handle
            .update(cx, |shell, _, _| {
                let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
                let layout = grid.state.borrow().layout;
                layout.expect("a drawn grid")
            })
            .unwrap()
    };
    let plain = layout(&mut cx);
    handle
        .update(&mut cx, |shell, _, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            let held = &host.pane.held;
            let mut rows = held.rows.clone();
            rows[0].tags = Some(vec!["Red".into(), "Blue".into()]);
            host.pane.held = Rc::new(Held {
                listing: held.listing,
                total: held.total,
                start: held.start,
                rows,
            });
            cx.notify();
        })
        .unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    assert_eq!(drawn(&mut vcx, handle), (None, 2), "at rest");
    // The folder's first tag gives every tile the room its dots need, through the pane's own latch.
    let tagged = layout(&mut cx);
    let room = plain.pad_y - plain.metrics.hairline;
    assert_eq!(
        tagged.cell_height - plain.cell_height,
        tile_mark_reserve(room, plain.metrics.caption_line, DOT_SIZE)
    );
    assert!(tagged.cell_height > plain.cell_height);

    let folder = tile(&mut cx, handle, 0);
    let file = tile(&mut cx, handle, 1);
    let other = tile(&mut cx, handle, 2);
    hold(&mut vcx, file, folder, Modifiers::default());
    assert_eq!(drawn(&mut vcx, handle), (Some(DropKind::Move), 0), "entry");
    hold_keys(&mut vcx, folder, Modifiers::control());
    assert_eq!(drawn(&mut vcx, handle), (Some(DropKind::Copy), 0));
    hold_keys(&mut vcx, folder, Modifiers::control_shift());
    assert_eq!(drawn(&mut vcx, handle), (Some(DropKind::Link), 0));
    vcx.simulate_mouse_move(other, Some(MouseButton::Left), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(drawn(&mut vcx, handle), (None, 2), "the drag left the tile");
    vcx.simulate_mouse_up(other, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(drawn(&mut vcx, handle), (None, 2), "the drag ended");
}
