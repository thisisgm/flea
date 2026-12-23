//! The drawn context menu offers Paste for a path held as plain text, and Paste As only for files.
use super::paste_origin_tests::{answer, dual, side};
use super::paste_path_tests::{folder, open, settle, write, wrote_files};
use super::{edit, frame};
use crate::window::user_keys_tests::cleanup;
use gpui::{point, px, MouseButton, TestAppContext, VisualTestContext};

const TEXT: &str = r#"{"t":"clip","op":"changed","clip":"text","paths":[],"token":""}"#;

#[gpui::test]
fn a_right_click_on_the_other_pane_pastes_a_copied_folder_path_there(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, mut left) = open(cx);
    let mut right = dual(cx, handle);
    for pane in [0, 1] {
        answer(cx, handle, pane, TEXT);
    }
    write(cx, &dir);
    edit(cx, handle, |shell, _, _| {
        shell.launch.settings.data =
            flea::jsondoc::parse(r#"{"keys":"default","menu":{"hidden":[]}}"#).unwrap();
        assert!(!shell.clipboard.board.watch_failed(1), "a healthy watch");
    });
    frame(cx, handle);
    // The right pane is empty, so its middle is background.
    let at = edit(cx, handle, |_, window, _| {
        let size = window.viewport_size();
        point(size.width * 0.75, size.height * 0.5)
    });
    let visual = &mut VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Right, Default::default());
    visual.simulate_mouse_up(at, MouseButton::Right, Default::default());
    frame(cx, handle);
    let at = edit(cx, handle, |shell, _, _| {
        let capture = shell.menu.captured.as_ref().expect("the menu opened");
        assert_eq!((capture.side, capture.background), (1, true));
        let menu = shell.menu.menu.borrow();
        let card = menu.card.as_ref().expect("the menu drew");
        let row = card.entries.iter().position(|row| row.action == "paste");
        let row = row.expect("Paste is listed");
        assert!(!card.entries[row].disabled, "text enables Paste");
        assert!(card.entries.iter().all(|row| row.action != "pasteAs"));
        point(px(card.frame.x + 50.), px(card.row_screen_top(row) + 12.))
    });
    edit(cx, handle, |shell, _, _| {
        let sheet = shell.sheet_menus();
        let row = |action: &str| sheet.iter().find(|row| row.action == action).unwrap();
        assert!(!row("paste").disabled && row("pasteAs").disabled);
    });
    left();
    right();
    let visual = &mut VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Default::default());
    visual.simulate_mouse_up(at, MouseButton::Left, Default::default());
    settle(cx, handle);
    assert_eq!(side(cx, handle, 1), dir, "the right pane opens the folder");
    assert_eq!(side(cx, handle, 0), "/files", "the left pane stays");
    assert!(left().iter().all(|line| !line.contains(r#""c":"list""#)));
    assert!(!wrote_files(&right()));
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    cleanup(&root);
}
