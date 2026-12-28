//! Round 17 first-frame reveal controls after a view switch.
use super::*;

fn read_grid_drawn(picker: &Picker, cx: &gpui::App) -> Vec<(usize, bool)> {
    let view = picker.browse.listing.read(cx);
    let state = view.grid_state();
    state
        .borrow()
        .drawn()
        .iter()
        .map(|tile| (tile.listing, tile.cursor))
        .collect()
}

fn read_list_drawn(picker: &Picker, cx: &gpui::App) -> Vec<(usize, bool)> {
    let view = picker.browse.listing.read(cx);
    let state = view.list_state();
    state
        .borrow()
        .visible()
        .iter()
        .map(|row| (row.index, row.state.cursor))
        .collect()
}

fn drawn_frame(picker: &Picker, cx: &gpui::App) -> Vec<(usize, bool)> {
    if picker.browse.listing.read(cx).view_mode() == "grid" {
        read_grid_drawn(picker, cx)
    } else {
        read_list_drawn(picker, cx)
    }
}

fn switch_and_frame(
    f: &mut Fixture,
    mode: &str,
    act: impl FnOnce(&mut Picker, &mut gpui::Context<Picker>),
) -> Vec<(usize, bool)> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.user_set_view(mode, cx);
            act(picker, cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
        drawn_frame(picker.read(cx), cx)
    })
}

fn next_frame(f: &mut Fixture) -> Vec<(usize, bool)> {
    f.cx.run_until_parked();
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        drawn_frame(picker.read(cx), cx)
    })
}

fn list_focus_500<'a>(cx: &'a mut TestAppContext) -> (Fixture<'a>, Vec<String>) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    draw(&mut f);
    let before = f.listing.sent().len();
    f.update(|p, cx| p.move_cursor(500, cx));
    assert!(
        drain_windows(&mut f, before, &names, 1) > 0,
        "cursor window"
    );
    draw(&mut f);
    (f, names)
}

fn cursor_tiles(frame: &[(usize, bool)]) -> Vec<usize> {
    frame
        .iter()
        .filter_map(|&(index, cursor)| cursor.then_some(index))
        .collect()
}

#[gpui::test]
fn r17_normal_list_to_grid_draws_focused_tile_on_first_frame(cx: &mut TestAppContext) {
    let (mut f, _names) = list_focus_500(cx);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    let first = switch_and_frame(&mut f, "grid", |_, _| {});
    assert_eq!(cursor_tiles(&first), [500], "first frame cursor tile");
    assert!(
        first
            .iter()
            .all(|&(index, _)| !(875..=909).contains(&index)),
        "old fallback frame appeared: {first:?}"
    );
    assert_eq!(first.len(), 35, "first frame fills the grid");
    let second = next_frame(&mut f);
    assert_eq!(first, second, "second frame keeps the revealed viewport");
}

#[gpui::test]
fn r17_refused_list_to_grid_draws_focused_tile_on_first_frame(cx: &mut TestAppContext) {
    let (mut f, _names) = super::r15::stale_cursor_500(cx);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    let first = switch_and_frame(&mut f, "grid", |_, _| {});
    assert_eq!(cursor_tiles(&first), [500], "first frame cursor tile");
    assert!(
        first
            .iter()
            .all(|&(index, _)| !(875..=909).contains(&index)),
        "old fallback frame appeared: {first:?}"
    );
    assert_eq!(first.len(), 35, "first frame fills the grid");
    let second = next_frame(&mut f);
    assert_eq!(first, second, "second frame keeps the revealed viewport");
}

#[gpui::test]
fn r17_grid_to_list_draws_focused_row_on_first_frame_with_stale_list_bounds(
    cx: &mut TestAppContext,
) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    draw(&mut f);
    let before = f.listing.sent().len();
    f.update(|p, cx| p.move_cursor(500, cx));
    assert!(
        drain_windows(&mut f, before, &names, 1) > 0,
        "cursor window"
    );
    draw(&mut f);
    f.update(|p, cx| p.user_set_view("grid", cx));
    draw(&mut f);
    f.cx.simulate_resize(gpui::size(px(1280.), px(320.)));
    draw(&mut f);
    let first = switch_and_frame(&mut f, "list", |_, _| {});
    assert_eq!(cursor_tiles(&first), [500], "first frame cursor row");
    let second = next_frame(&mut f);
    assert_eq!(first, second, "second frame keeps the revealed rows");
}

#[gpui::test]
fn r17_move_cursor_after_view_switch_reveals_new_cursor_on_first_frame(cx: &mut TestAppContext) {
    let (mut f, _names) = list_focus_500(cx);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    let first = switch_and_frame(&mut f, "grid", |picker, cx| picker.move_cursor(550, cx));
    assert_eq!(
        cursor_tiles(&first),
        [550],
        "first frame must reveal the new cursor: {first:?}"
    );
    let second = next_frame(&mut f);
    assert_eq!(first, second, "second frame keeps the new cursor");
}

#[gpui::test]
fn r17_explicit_scroll_at_current_position_cancels_pending_reveal(cx: &mut TestAppContext) {
    let (mut f, _names) = list_focus_500(cx);
    f.update(|p, cx| {
        p.browse.listing.update(cx, |view, _| view.set_scroll_y(0.));
    });
    draw(&mut f);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    let mut kept = 0.;
    let first = switch_and_frame(&mut f, "grid", |p, cx| {
        p.browse.listing.update(cx, |view, _| {
            kept = view.scroll_y();
            view.set_scroll_y(kept);
        });
    });
    let second = next_frame(&mut f);
    assert!(
        first.iter().all(|&(index, _)| index != 500)
            && second.iter().all(|&(index, _)| index != 500),
        "explicit scroll at the current position must cancel reveal: first={first:?} second={second:?}"
    );
    let scroll = f.update(|p, cx| p.browse.listing.read(cx).scroll_y());
    assert_eq!(scroll, kept, "explicit scroll position survives");
}
