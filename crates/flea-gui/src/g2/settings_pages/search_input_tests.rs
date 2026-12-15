//! Settings search icon button, immediate typing without a paint barrier, AltGr input and Plugins focus isolation.
use super::{tests::panel, SettingsView};
use crate::backend::Backend;
use gpui::{KeyDownEvent, Keystroke, Modifiers, TestAppContext};

fn key_event(key: &str, text: Option<&str>, modifiers: Modifiers) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            key_char: text.map(Into::into),
            modifiers,
            ..Default::default()
        },
        is_held: false,
        prefer_character_input: false,
    }
}

#[gpui::test]
fn typing_immediately_after_slash_and_clear_works_without_intermediate_paint(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Dispatch '/' followed immediately by 't', 'h', 'u' without any draw() between them.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.panel.key("/", "/", false);
            view.flush(cx);
            assert!(
                view.editor.drawn.borrow().line.registered.is_none(),
                "precondition: search field has not painted yet"
            );
            for letter in ["t", "h", "u"] {
                let event = key_event(letter, Some(letter), Modifiers::none());
                assert!(view.query_key(&event, window, cx));
            }
            assert_eq!(view.panel.query.as_deref(), Some("thu"));
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Clear resets line.registered to None; immediate typing must still work before the next paint.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.editor.clear();
            view.panel.query_changed(String::new());
            view.flush(cx);
            assert!(view.editor.drawn.borrow().line.registered.is_none());
            let event = key_event("m", Some("m"), Modifiers::none());
            assert!(view.query_key(&event, window, cx));
            assert_eq!(view.panel.query.as_deref(), Some("m"));
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let clear = view.read_with(cx, |view, _| {
        view.probe.bounds("search-clear").unwrap().center()
    });
    cx.simulate_click(clear, Modifiers::none());
    cx.simulate_keystrokes("x");
    view.read_with(cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some("x"));
    });
}

#[gpui::test]
fn altgr_characters_type_into_settings_search_while_ctrl_chords_do_not(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_keystrokes("/");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let ctrl_alt = Modifiers {
        control: true,
        alt: true,
        ..Default::default()
    };
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            assert!(view.query_key(&key_event("@", Some("@"), alt), window, cx));
            assert!(view.query_key(&key_event("~", Some("~"), ctrl_alt), window, cx));
            assert!(view.query_key(&key_event("q", Some("q"), ctrl), window, cx));
            assert_eq!(view.panel.query.as_deref(), Some("@~"));
        });
    });
}

#[gpui::test]
fn header_search_icon_toggles_search_and_allows_immediate_typing(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uischema::defaults();
        shell.open_settings(window, cx);
        shell
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let toggle = shell.read_with(cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let bounds = view
            .probe
            .bounds("search-toggle")
            .expect("header search icon must be drawn");
        let title = view.probe.bounds("title").expect("title must be drawn");
        assert!(bounds.origin.x > title.origin.x + title.size.width);
        bounds.center()
    });
    cx.simulate_click(toggle, Modifiers::none());
    shell.read_with(cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert_eq!(panel.query.as_deref(), Some(""));
    });
    cx.simulate_keystrokes("t h u m b");
    shell.read_with(cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert_eq!(panel.query.as_deref(), Some("thumb"));
        assert!(panel.hit_target().is_some());
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let toggle = shell.read_with(cx, |shell, cx| {
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .probe
            .bounds("search-toggle")
            .unwrap()
            .center()
    });
    cx.simulate_click(toggle, Modifiers::none());
    shell.read_with(cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert_eq!(panel.query, None);
    });
}

#[gpui::test]
fn plugins_sync_and_card_takes_text_preserve_settings_search_input(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uischema::defaults();
        shell.open_settings(window, cx);
        shell
    });
    // Navigate to Plugins pane, then press '/' to open Settings search.
    cx.simulate_keystrokes("tab down down enter");
    shell.update_in(cx, |shell, window, cx| {
        shell.sync_settings(window, cx);
        assert_eq!(
            shell
                .settings
                .panel
                .as_ref()
                .unwrap()
                .read(cx)
                .panel
                .section,
            "plugins"
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("/");
    // Re-running sync_settings with empty query must not hand focus back to PluginsPane.
    shell.update_in(cx, |shell, window, cx| {
        shell.sync_settings(window, cx);
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_eq!(view.panel.query.as_deref(), Some(""));
        assert!(view.focus.is_focused(window));
        let plain = key_event("a", Some("a"), Modifiers::none());
        assert!(shell.card_takes_text(&plain, window, cx));
    });
    cx.simulate_keystrokes("t h u m b");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell
                .settings
                .panel
                .as_ref()
                .unwrap()
                .read(cx)
                .panel
                .query
                .as_deref(),
            Some("thumb")
        );
    });
    cx.simulate_keystrokes("escape");
    shell.update_in(cx, |shell, window, cx| {
        let plain = key_event("a", Some("a"), Modifiers::none());
        assert!(!shell.card_takes_text(&plain, window, cx));
    });
}
