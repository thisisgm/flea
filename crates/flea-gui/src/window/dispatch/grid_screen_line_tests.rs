//! keepScreenLine in Grid: a folder left right after its scroll moved remembers the tile row where it was painted.
use super::super::test_shell::{land, open_root_with, row};
use crate::{grid::Shown, window::navigate::Step};
use gpui::TestAppContext;

#[gpui::test]
fn grid_remembers_a_scroll_moved_after_the_last_frame(cx: &mut TestAppContext) {
    let settings = r#""keys":"default","view":"grid","keepScreenLine":true"#;
    let (shell, cx) = open_root_with(cx, settings, None);
    let rows: Vec<_> = (0..240)
        .map(|i| row(&format!("item-{i:03}"), true))
        .collect();
    land(&shell, cx, "/files", rows.clone(), 1);
    // A keyboard move scrolls Grid and Enter opens the cursor folder before any frame draws the new scroll.
    let (cursor, scroll) = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            let grid = host.grid.as_mut().unwrap();
            let layout = grid.view.layout(Shown::All(240));
            let cursor = 10 * layout.columns + 1;
            let scroll = layout.clamp(layout.row_top(10) - 37.);
            assert!(scroll > 0.);
            grid.view.scroll = scroll;
            grid.view.glide = None;
            host.pane.cursor = cursor;
            assert_eq!(shell.step(0, Step::OpenCursor, window, cx), Ok(true));
            (cursor, scroll)
        })
    });
    let inside = format!("/files/item-{cursor:03}");
    land(&shell, cx, &inside, vec![row("inner", false)], 2);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.step(0, Step::Back, window, cx), Ok(true));
        })
    });
    land(&shell, cx, "/files", rows, 3);
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, cursor);
        let back = host.grid.as_ref().unwrap().view.scroll;
        assert!(
            (back - scroll).abs() < 0.5,
            "the tile row is back where it was painted when left: {back} vs {scroll}"
        );
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
