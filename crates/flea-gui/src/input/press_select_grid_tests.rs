use super::{mounted, named, selection};
use crate::{grid::Shown, state::Shell, window::pane::PaneHost, window::startup::View};
use gpui::{
    point, px, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
};
use std::rc::Rc;

fn shown(host: &PaneHost) -> Shown<'_> {
    host.filter
        .shown
        .as_deref()
        .map_or(Shown::All(host.pane.held.total), Shown::Only)
}

fn mounted_grid(cx: &mut TestAppContext, filtered: bool) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = mounted(cx);
    named(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            if filtered {
                let host = shell.panes[0].as_mut().unwrap();
                host.filter.shown = Some(Rc::from((0..120).step_by(2).collect::<Vec<_>>()));
            }
            shell.set_view(View::Grid, window, cx);
        });
    });
    cx.run_until_parked_with_frame();
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shown(shell.panes[0].as_ref().unwrap()).narrowed(), filtered);
    });
    (shell, cx)
}

fn second_line_row(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let shown = shown(host);
        let layout = host.grid.as_ref().unwrap().view.layout(shown);
        shown.at(layout.columns).unwrap()
    })
}

struct ClippedTile {
    row: usize,
    at: Point<Pixels>,
    held_scroll: f32,
    revealed_scroll: f32,
}

fn clip_tile(shell: &Entity<Shell>, cx: &mut VisualTestContext, row: usize) -> ClippedTile {
    let (held_scroll, revealed_scroll) = shell.update(cx, |shell, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        let filter = host.filter.shown.clone();
        let shown = filter
            .as_deref()
            .map_or(Shown::All(host.pane.held.total), Shown::Only);
        let index = shown.view_of(row).unwrap();
        let grid = host.grid.as_mut().unwrap();
        let layout = grid.view.layout(shown);
        let slot = layout.slot(layout.cell(0., index));
        let scroll = slot.y + slot.height / 2.;
        let revealed = layout.reveal(scroll, index);
        assert_ne!(revealed, scroll);
        grid.view.scroll = scroll;
        cx.notify();
        (scroll, revealed)
    });
    cx.run_until_parked_with_frame();
    let at = shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let state = host.grid.as_ref().unwrap().state.borrow();
        let slot = state.drawn_row(row).unwrap().slot;
        assert!(slot.y < 0. && slot.y + slot.height > 4.);
        let at = state.bounds.origin + point(px(slot.x + slot.width / 2.), px(4.));
        assert_eq!(state.scroll, held_scroll);
        assert_eq!(host.input.hit(at), Some(row));
        at
    });
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    ClippedTile {
        row,
        at,
        held_scroll,
        revealed_scroll,
    }
}

impl ClippedTile {
    fn press(&self, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        cx.simulate_mouse_down(self.at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(selection(shell, cx), (vec![self.row], self.row));
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let grid = host.grid.as_ref().unwrap();
            let state = grid.state.borrow();
            assert!(host.input.press.as_ref().unwrap().selected_on_press);
            assert_eq!(
                state.scroll, self.held_scroll,
                "Grid scrolled during the held press"
            );
            assert_eq!(host.input.hit(self.at), Some(self.row));
            assert!(host.input.tap.is_none());
        });
    }

    fn release(&self, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        cx.simulate_mouse_up(self.at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked_with_frame();
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let state = host.grid.as_ref().unwrap().state.borrow();
            assert!(
                host.input.tap.is_some(),
                "release passed the tile hit check"
            );
            assert!(host.input.press.is_none());
            assert_eq!(
                state.scroll, self.revealed_scroll,
                "Grid did not reveal the tile after release"
            );
            assert!(state.drawn_row(self.row).unwrap().cell.y >= 0.);
        });
    }
}

#[gpui::test]
fn gh506_grid_selects_the_pressed_tile_before_release(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted_grid(cx, false);
    let at = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let grid = host.grid.as_ref().unwrap().state.borrow();
        let tile = grid.drawn_row(2).unwrap();
        grid.bounds.origin
            + point(
                px(tile.slot.x + tile.slot.width / 2.),
                px(tile.slot.y + tile.slot.height / 2.),
            )
    });
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        selection(&shell, &mut cx),
        (vec![2], 2),
        "the press selects"
    );
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        selection(&shell, &mut cx),
        (vec![2], 2),
        "the release keeps it"
    );
}

fn clipped_grid_press_reveals_on_release(cx: &mut TestAppContext, filtered: bool) {
    let (shell, mut cx) = mounted_grid(cx, filtered);
    let row = second_line_row(&shell, &mut cx);
    let (selected, cursor) = selection(&shell, &mut cx);
    assert_ne!(cursor, row);
    assert!(!selected.contains(&row));
    let tile = clip_tile(&shell, &mut cx, row);
    tile.press(&shell, &mut cx);
    tile.release(&shell, &mut cx);
}

#[gpui::test]
fn gh512_clipped_grid_tile_stays_under_a_held_press(cx: &mut TestAppContext) {
    clipped_grid_press_reveals_on_release(cx, false);
}

#[gpui::test]
fn gh512_clipped_filtered_grid_tile_stays_under_a_held_press(cx: &mut TestAppContext) {
    clipped_grid_press_reveals_on_release(cx, true);
}

#[gpui::test]
fn gh512_clipped_grid_tile_at_cursor_reveals_after_release(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted_grid(cx, false);
    let row = second_line_row(&shell, &mut cx);
    let reveals = shell.update(&mut cx, |shell, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_ne!(host.pane.cursor, row);
        host.pane.cursor = row;
        *host.selected = vec![row];
        cx.notify();
        host.grid.as_ref().unwrap().view.counters.reveals
    });
    cx.run_until_parked_with_frame();
    shell.read_with(&cx, |shell, _| {
        let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
        assert!(
            grid.view.counters.reveals > reveals,
            "Grid followed the cursor"
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(selection(&shell, &mut cx), (vec![], row));

    let tile = clip_tile(&shell, &mut cx, row);
    tile.press(&shell, &mut cx);
    tile.release(&shell, &mut cx);
}

#[gpui::test]
fn gh512_clipped_grid_press_settles_landing_without_scrolling(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted_grid(cx, false);
    let row = second_line_row(&shell, &mut cx);
    let tile = clip_tile(&shell, &mut cx, row);
    cx.run_until_parked_with_frame();
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_ne!(host.pane.cursor, row);
        assert!(!host.selected.contains(&row));
        assert!(host.pane.held.row(row).is_some());
        // Seed a landing ready to settle at the next frame, after mouse-down uses the painted hit.
        let view = &mut host.grid.as_mut().unwrap().view;
        assert!(!view.landing_wait);
        view.landing_wait = true;
        view.landing_start = Some(host.pane.held.start);
    });

    tile.press(&shell, &mut cx);
    cx.run_until_parked_with_frame();
    shell.read_with(&cx, |shell, _| {
        let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
        assert!(!grid.view.landing_wait, "press settled the landing");
    });
    tile.release(&shell, &mut cx);
}
