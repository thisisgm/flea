//! The scrollKeepsCursor setting reaches the panes as soon as the settings change, and never the Columns view.
use crate::{backend::Backend, state::tests::shell_with, window::startup::View};
use gpui::{px, size, TestAppContext, TestDispatcher};

#[test]
fn a_settings_change_hands_the_choice_to_the_list_pane_but_not_to_columns() {
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    );
    let (backend, _requests) = Backend::test_channel();
    let window = cx.open_window(size(px(1000.), px(700.)), |_, cx| shell_with(backend, cx));
    window
        .update(&mut cx, |shell, window, cx| {
            let keeps = |shell: &crate::state::Shell| {
                shell.panes[0].as_ref().unwrap().input.scroll_cursor
                    == crate::input::ScrollCursor::Keep
            };
            shell.set_view(View::List, window, cx);
            let mut data = shell.launch.settings.data.clone();
            if let flea::jsondoc::Json::Obj(fields) = &mut data {
                fields.retain(|(key, _)| key != "scrollKeepsCursor");
                fields.push(("scrollKeepsCursor".into(), flea::jsondoc::Json::Bool(true)));
            }
            // A scroll with the setting off left a pull from row 0 to row 9.
            shell.panes[0].as_mut().unwrap().input.pulled = Some(crate::input::Pull {
                from: 0,
                to: 9,
                listing: 1,
            });
            // No frame in between: the change alone hands it to the pane, and drops the old pull.
            shell.apply_settings(data, window, cx);
            assert!(keeps(shell));
            assert!(shell.panes[0].as_ref().unwrap().input.pulled.is_none());
            shell.set_view(View::Columns, window, cx);
            shell.sync_scroll_keeps_cursor();
            assert!(!keeps(shell), "Columns keeps pulling the cursor along");
        })
        .unwrap();
}

#[gpui::test]
fn a_cursor_key_after_scrolling_resumes_from_the_original_row(cx: &mut TestAppContext) {
    use crate::input::ScrollCursor;
    use crate::window::startup::View;
    use flea::keys::Context as Keys;

    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(View::List, window, cx);
            shell.keyboard.context = Keys::Listing;
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.set_height(300.);
            host.pane.set_row_height(20.);
            host.pane.cursor = 12;
            host.input.scroll_cursor = ScrollCursor::Keep;
            host.pane.scroll_to(10_000.);
            host.input
                .scrolled(host.pane.scroll_y, &mut host.pane.cursor);
            assert_eq!(host.pane.cursor, 12);
            assert!(shell.input_action("cursorDown", window, cx));
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            assert_eq!(pane.cursor, 13);
            let y = pane.cursor as f32 * pane.row_height();
            assert!(
                pane.scroll_y <= y
                    && y + pane.row_height() <= pane.scroll_y + pane.viewport_height()
            );
        });
    });
}
