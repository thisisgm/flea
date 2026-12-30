//! A folder left in the middle of a wheel glide returns its row to the line it was painted on.
use super::*;

// The cursor row's line as the last frame painted it.
fn painted(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: &str) -> f32 {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let input = match view {
            "grid" => {
                let grid = host.grid.as_ref().unwrap();
                let state = grid.state.borrow();
                let tile = state.drawn_row(host.pane.cursor);
                return tile.expect("a painted tile").cell.y;
            }
            "columns" => &host.columns.as_ref().unwrap().scroll[Slot::Active.index()].input,
            _ => &host.input,
        };
        host.pane.cursor as f32 * host.pane.row_height() - input.drawn(host.pane.scroll_y)
    })
}

#[gpui::test]
fn a_folder_left_during_a_glide_returns_to_the_painted_line(cx: &mut TestAppContext) {
    for view in ["list", "grid", "columns", "dual"] {
        for back in [Step::Back, Step::Up] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            let (over, _) = points(&shell, &mut cx);
            cx.simulate_event(ScrollEvent {
                position: over,
                delta: ScrollDelta::Lines(point(0., -1.)),
                modifiers: Modifiers::none(),
                touch_phase: TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            });
            // Part of the way, so the row is painted between the line it left and the one it is going to.
            cx.advance_clock(std::time::Duration::from_millis(40));
            draw(&mut cx);
            let left = painted(&shell, &mut cx, view);
            assert!(left < 216. && left > 122., "{view} {left} is mid glide");
            step(&shell, &mut cx, 0, Step::OpenCursor);
            let inside = format!("/files/{}", name(DEEP));
            serve(&shell, &mut cx, 0, &inside, &child());
            step(&shell, &mut cx, 0, back.clone());
            serve(&shell, &mut cx, 0, "/files", &all());
            let (row, line) = stood(&shell, &mut cx, 0);
            assert_eq!(row, name(DEEP), "{view} {back:?}");
            assert!((line - left).abs() < 0.01, "{view} {back:?} {left} {line}");
            close(&shell, &mut cx);
        }
    }
}
