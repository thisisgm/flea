//! The inline rename field in Columns and Grid: F2 draws the framed field over the cursor's name with its stem selected, and typing and Enter rename.
use super::{
    rename_tests::{close, draw, editing, notice, ready, receive, sent},
    test_shell::set_cursor,
};
use crate::{
    backend::Event as BackendEvent,
    columns::geometry::{cells_in, Slot},
    state::Shell,
    window::{startup::View, u07_tests::read},
};
use gpui::{
    point, px, Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext,
};
use std::time::Duration;

fn frame(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    shell.read_with(cx, |shell, _| shell.rename.edit.as_ref()?.line.frame)
}

fn switch(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
    draw(cx);
    set_cursor(shell, cx, 2);
    // The view's own element mounts once the swap that follows the cursor has had its time.
    for _ in 0..4 {
        cx.advance_clock(Duration::from_millis(400));
        draw(cx);
    }
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().drawn_view),
        Some(view),
        "{view:?} drew the pane"
    );
}

// Typing replaces the selected stem and Enter sends the rename, the same in every view.
fn types_and_sends(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    lines: &mut super::rename_tests::Lines,
) {
    // The view switch's own requests went out first.
    sent(lines);
    cx.simulate_input("draft");
    assert_eq!(editing(shell, cx).unwrap().1, "draft.txt");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(lines),
        [
            r#"{"c":"rename","path":"/files/notes.txt","to":"draft.txt","menuId":0,"source":"1:2:32768"}"#
        ]
    );
}

#[gpui::test]
fn f2_in_columns_draws_the_field_over_the_active_tracks_name(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    switch(&shell, &mut cx, View::Columns);
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    assert_eq!(
        editing(&shell, &mut cx),
        Some((2, "notes.txt".into(), "notes".into())),
        "the editor opens on the cursor row with its stem selected"
    );
    let frame = frame(&shell, &mut cx).expect("Columns drew the rename field");
    let (track, scroll, name_x) = shell.read_with(&cx, |shell, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let paint = columns.painters.get(Slot::Active).unwrap().borrow();
        let drawn = paint.drawn.as_ref().unwrap();
        (drawn.bounds, drawn.scroll, drawn.metrics.label_x())
    });
    let row = crate::list::pane::ROW_HEIGHT;
    let top = track.origin.y + px(2. * row - scroll.max(0.));
    assert_eq!(
        frame.origin.x,
        track.origin.x + px(name_x),
        "the frame sits on the name column"
    );
    assert!(
        frame.top() >= top && frame.bottom() <= top + px(row),
        "the frame sits inside the cursor row: {frame:?} against {top:?}"
    );
    assert_eq!(
        frame.right(),
        columns_name_right(&shell, &mut cx, false),
        "the file's field ends at the drawn name cell"
    );
    types_and_sends(&shell, &mut cx, &mut lines);
    close(&shell, &mut cx);
}

#[gpui::test]
fn f2_in_grid_draws_the_field_in_place_of_the_tiles_caption(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    switch(&shell, &mut cx, View::Grid);
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    assert_eq!(
        editing(&shell, &mut cx),
        Some((2, "notes.txt".into(), "notes".into())),
        "the editor opens on the cursor tile with its stem selected: {}",
        notice(&shell, &mut cx)
    );
    let frame = frame(&shell, &mut cx).expect("Grid drew the rename field");
    let (cell, caption, origin, hidden) = shell.read_with(&cx, |shell, _| {
        let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
        let state = grid.state.borrow();
        let tile = state.drawn_row(2).expect("the cursor tile was drawn");
        (tile.cell, tile.caption, state.bounds.origin, tile.editing)
    });
    assert!(hidden, "the tile under the field drops its own caption");
    assert_eq!(
        frame.origin.x,
        origin.x + px(caption.x),
        "the frame starts at the caption's left"
    );
    assert_eq!(
        frame.origin.y,
        origin.y + px(caption.y),
        "the frame takes the caption's first line"
    );
    assert!(
        frame.right() <= origin.x + px(cell.x + cell.width),
        "the frame stays inside its tile"
    );
    types_and_sends(&shell, &mut cx, &mut lines);
    close(&shell, &mut cx);
}

// PaneWire.qml openRenameOnArrival: New Folder's arrival opens the same field in Columns and Grid, its whole name selected.
#[gpui::test]
fn a_new_folder_arrival_opens_the_field_in_columns_and_grid(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = ready(cx, "default");
    for view in [View::Columns, View::Grid] {
        switch(&shell, &mut cx, view);
        set_cursor(&shell, &mut cx, 0);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.operations.fileops.arrival[0] = Some("/files/beta".into());
                shell.fileops_arrival(0, window, cx);
            })
        });
        draw(&mut cx);
        assert_eq!(
            editing(&shell, &mut cx),
            Some((1, "beta".into(), "beta".into())),
            "{view:?} opens the editor on the new folder with its name selected"
        );
        let frame = frame(&shell, &mut cx).expect("the field drew over the new folder");
        let clip = clip(&shell, &mut cx, view);
        assert!(
            frame.top() >= clip.top() && frame.bottom() <= clip.bottom(),
            "{view:?} drew the field inside its view"
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(editing(&shell, &mut cx), None);
    }
    close(&shell, &mut cx);
}

// A New Folder that sorts past the first screen still opens its field: the landing reveals it before the field asks where it stands.
fn new_folder_off_screen(cx: &mut TestAppContext, view: View) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    let mut rows: Vec<_> = (0..120)
        .map(|at| super::test_shell::row(&format!("d{at:03}"), true))
        .collect();
    rows.insert(110, super::test_shell::row("New Folder", true));
    switch(&shell, &mut cx, view);
    sent(&mut lines);
    cx.simulate_keystrokes("ctrl-shift-n");
    assert_eq!(
        sent(&mut lines),
        [super::fileops_tests::creation_request(
            &shell,
            &mut cx,
            r#"{"c":"mkdir","path":"/files","defaultBase":"New Folder"}"#
        )]
    );
    super::fileops_tests::reply(
        &shell,
        &mut cx,
        r#"{"t":"made","ok":true,"path":"/files/New Folder"}"#,
    );
    super::test_shell::land(&shell, &mut cx, "/files", rows, 2);
    draw(&mut cx);
    assert_eq!(
        editing(&shell, &mut cx),
        Some((110, "New Folder".into(), "New Folder".into())),
        "{view:?} keeps the editor on the off-screen arrival"
    );
    assert!(
        scrolled(&shell, &mut cx, view) > 0.,
        "{view:?} scrolled to reveal the arrival"
    );
    let frame = frame(&shell, &mut cx).expect("the field drew over the arrival");
    let clip = clip(&shell, &mut cx, view);
    assert!(
        frame.top() >= clip.top() && frame.bottom() <= clip.bottom(),
        "{view:?} drew the field inside the scrolled view: {frame:?} in {clip:?}"
    );
    if view == View::Columns {
        assert_eq!(
            frame.right(),
            columns_name_right(&shell, &mut cx, true),
            "the folder's field ends before its chevron"
        );
    }
    close(&shell, &mut cx);
}

fn columns_name_right(shell: &Entity<Shell>, cx: &mut VisualTestContext, chevron: bool) -> Pixels {
    shell.read_with(cx, |shell, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let paint = columns.painters.get(Slot::Active).unwrap().borrow();
        let drawn = paint.drawn.as_ref().unwrap();
        let cells = cells_in(
            drawn.bounds.size.width.into(),
            &drawn.metrics,
            drawn.shows_size,
            chevron,
            drawn.size_w,
        );
        drawn.bounds.left() + px(cells.name_right)
    })
}

// The scroll offset the side's view drew last.
fn scrolled(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) -> f32 {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        match view {
            View::Columns => {
                let columns = host.columns.as_ref().unwrap();
                let paint = columns.painters.get(Slot::Active).unwrap().borrow();
                paint.drawn.as_ref().unwrap().scroll
            }
            View::Grid => host.grid.as_ref().unwrap().state.borrow().scroll,
            _ => host.list.borrow().drawn.scroll_y,
        }
    })
}

// The bounds the side's view drew last: the active track, the grid or the list.
fn clip(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) -> Bounds<Pixels> {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        match view {
            View::Columns => {
                let columns = host.columns.as_ref().unwrap();
                let paint = columns.painters.get(Slot::Active).unwrap().borrow();
                paint.drawn.as_ref().unwrap().bounds
            }
            View::Grid => host.grid.as_ref().unwrap().state.borrow().bounds,
            _ => host.list.borrow().drawn.bounds,
        }
    })
}

#[gpui::test]
fn a_new_folder_off_screen_keeps_its_field_in_list(cx: &mut TestAppContext) {
    new_folder_off_screen(cx, View::List);
}

#[gpui::test]
fn a_new_folder_off_screen_keeps_its_field_in_columns(cx: &mut TestAppContext) {
    new_folder_off_screen(cx, View::Columns);
}

#[gpui::test]
fn a_new_folder_off_screen_keeps_its_field_in_grid(cx: &mut TestAppContext) {
    new_folder_off_screen(cx, View::Grid);
}

// A Grid edit stays while any of its tile shows, even with the field itself scrolled away, and drops uncommitted once the tile has gone.
#[gpui::test]
fn a_grid_edit_drops_only_once_its_whole_tile_leaves_the_view(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    let rows: Vec<_> = (0..120)
        .map(|at| super::test_shell::row(&format!("d{at:03}"), true))
        .collect();
    super::test_shell::land(&shell, &mut cx, "/files", rows, 2);
    switch(&shell, &mut cx, View::Grid);
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    assert!(
        editing(&shell, &mut cx).is_some(),
        "F2 opens the editor on the first tile"
    );
    let (cell, field) = shell.read_with(&cx, |shell, _| {
        let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
        let state = grid.state.borrow();
        let tile = state.drawn_row(0).expect("the first tile was drawn");
        let field = shell.rename.edit.as_ref().unwrap().line.frame.unwrap();
        (tile.cell, f32::from(field.bottom() - state.bounds.origin.y))
    });
    cx.simulate_input("draft");
    // The field's band is above the view, the tile's lower edge still shows.
    grid_scroll(&shell, &mut cx, field + 1.);
    assert!(
        field + 1. < cell.y + cell.height,
        "the tile still reaches into the view"
    );
    assert!(
        editing(&shell, &mut cx).is_some(),
        "a partly shown tile keeps its edit"
    );
    sent(&mut lines);
    grid_scroll(&shell, &mut cx, cell.y + cell.height + 1.);
    assert_eq!(
        editing(&shell, &mut cx),
        None,
        "a tile wholly out drops its edit"
    );
    assert_eq!(sent(&mut lines), Vec::<String>::new(), "with no commit");
    close(&shell, &mut cx);
}

// A List or Columns edit outlives its field band while the row still shows, and drops uncommitted, typed draft and all, once the whole row has gone.
fn drops_once_row_leaves(cx: &mut TestAppContext, view: View) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    let rows: Vec<_> = (0..120)
        .map(|at| super::test_shell::row(&format!("f{at:03}.txt"), false))
        .collect();
    super::test_shell::land(&shell, &mut cx, "/files", rows, 2);
    switch(&shell, &mut cx, view);
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    assert!(
        editing(&shell, &mut cx).is_some(),
        "F2 opens the editor on row 2"
    );
    cx.simulate_input("draft");
    let row = match view {
        View::Columns => crate::list::pane::ROW_HEIGHT,
        _ => shell.read_with(&cx, |shell, _| {
            shell.panes[0]
                .as_ref()
                .unwrap()
                .list
                .borrow()
                .drawn
                .metrics
                .row
        }),
    };
    // Row 2's last pixel still shows.
    list_scroll(&shell, &mut cx, 3. * row - 1.);
    assert!(
        editing(&shell, &mut cx).is_some(),
        "{view:?}: a partly shown row keeps its edit"
    );
    let field = frame(&shell, &mut cx).expect("the field still stands over its row");
    assert!(
        field.bottom() <= clip(&shell, &mut cx, view).top(),
        "{view:?}: the field band itself is above the view"
    );
    sent(&mut lines);
    list_scroll(&shell, &mut cx, 3. * row + 1.);
    assert_eq!(
        editing(&shell, &mut cx),
        None,
        "{view:?}: a row wholly out drops its edit"
    );
    assert_eq!(sent(&mut lines), Vec::<String>::new(), "with no commit");
    close(&shell, &mut cx);
}

fn grid_scroll(shell: &Entity<Shell>, cx: &mut VisualTestContext, to: f32) {
    shell.update(cx, |shell, _| {
        shell.panes[0]
            .as_mut()
            .unwrap()
            .grid
            .as_mut()
            .unwrap()
            .view
            .scroll = to
    });
    draw(cx);
}

fn list_scroll(shell: &Entity<Shell>, cx: &mut VisualTestContext, to: f32) {
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.scroll_to(to)
    });
    draw(cx);
}

#[path = "rename_views_clash_tests.rs"]
mod extracted;
