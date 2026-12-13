//! The panel is reused across openings. Its search editor still needs a fresh input session.
use crate::{backend::Backend, state::tests::shell_with};
use gpui::TestAppContext;

#[gpui::test]
fn settings_search_accepts_input_after_closing_and_reopening(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    for term in ["view", "size"] {
        shell.update_in(cx, |shell, window, cx| shell.open_settings(window, cx));
        cx.simulate_keystrokes("/");
        cx.simulate_input(term);
        shell.read_with(cx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_eq!(view.panel.query.as_deref(), Some(term));
        });
        cx.simulate_keystrokes("escape escape");
        assert!(!shell.read_with(cx, |shell, _| shell.settings.opened));
    }
}
