use super::*;

/// Enter on the plugin row, then a click on the built-in one, both before a draw takes either from the queue.
fn enter_then_click(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    focus_row(shell, ROW, cx);
    let position = centre(shell, "Built in", cx);
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.update(|window, cx| {
        window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
        click_now(position, window, cx);
    });
    cx.run_until_parked();
    frame(cx);
}

#[gpui::test]
fn plugin_rail_enter_then_a_built_in_click_before_the_draw_opens_only_the_folder(
    cx: &mut TestAppContext,
) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    settle(&shell, "/files", &mut cx);
    add_built_in(&shell, &mut cx);
    enter_then_click(&shell, &mut cx);
    if mounts.mounting() {
        finish(&mounts, &mut cx);
    }
    assert_eq!(place(&shell, 0, &mut cx), PHOTOS, "the later click stands");
    assert!(on_rail(&shell, &mut cx), "a click moves no keyboard");
    assert!(!mounts.mounting(), "the older row asks for no mount");
}

/// A click on the folder already shown sends the pane nowhere, so the older mount still opens, without the keyboard.
#[gpui::test]
fn plugin_rail_enter_then_a_click_on_the_open_folder_before_the_draw_still_mounts(
    cx: &mut TestAppContext,
) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    step(&shell, Step::OpenPlace(PHOTOS.into()), &mut cx);
    settle(&shell, PHOTOS, &mut cx);
    add_built_in(&shell, &mut cx);
    enter_then_click(&shell, &mut cx);
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert!(on_rail(&shell, &mut cx), "the click owns the keyboard");
}

/// A newer folder in the other pane leaves this pane's older row alone.
#[gpui::test]
fn plugin_rail_a_folder_chosen_for_the_other_pane_before_the_draw_leaves_the_mount(
    cx: &mut TestAppContext,
) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    settle(&shell, "/files", &mut cx);
    let (right, _requests) = crate::backend::Backend::test_lines();
    shell.update(&mut cx, |s, cx| {
        s.panes[1] = shell_with(right, cx).panes[0].take();
        s.view = View::Dual;
    });
    add_built_in(&shell, &mut cx);
    focus_row(&shell, ROW, &mut cx);
    let (row, folder) = (
        index(&shell, ROW, &mut cx),
        index(&shell, "Built in", &mut cx),
    );
    shell.update(&mut cx, |s, cx| {
        s.rail.as_ref().unwrap().places.update(cx, |places, cx| {
            for (side, row) in [(0, row), (1, folder)] {
                places.side = side;
                places.activate(row, cx);
            }
        })
    });
    frame(&mut cx);
    assert_eq!(place(&shell, 1, &mut cx), PHOTOS);
    finish(&mounts, &mut cx);
    assert_eq!(
        place(&shell, 0, &mut cx),
        REMOTE,
        "the mount still opens here"
    );
    assert_eq!(place(&shell, 1, &mut cx), PHOTOS);
}
