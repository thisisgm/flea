use super::{
    input_tests::{catalog, palette},
    view::NetworkView,
};

#[gpui::test]
fn server_first_plain_key_edits_the_new_field_before_its_first_paint(
    cx: &mut gpui::TestAppContext,
) {
    use super::dialog::Focus;
    let (_root, catalog) = catalog();
    let (card, mut cx) = cx.add_window_view(|_, cx| NetworkView::new(catalog, palette(), cx));
    card.update_in(&mut cx, |view, window, cx| view.open(window, cx));
    card.update_in(&mut cx, |view, window, cx| {
        view.model.focus = Focus::Host;
        view.load_input();
        assert!(!view.ime_active(window));
        let event = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: "a".into(),
                key_char: Some("a".into()),
                modifiers: gpui::Modifiers::none(),
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        };
        view.key(&event, window, cx);
        assert_eq!(view.model.form.host, "a");
        assert!(!view.ime_active(window));
    });
}

#[gpui::test]
fn window_deactivation_releases_the_network_password_eye(cx: &mut gpui::TestAppContext) {
    let (_root, catalog) = catalog();
    let (card, mut cx) = cx.add_window_view(|_, cx| NetworkView::new(catalog, palette(), cx));
    cx.update(|window, _| window.activate_window());
    card.update_in(&mut cx, |view, window, cx| {
        view.open(window, cx);
        view.model.pick(0);
        view.model.focus = super::dialog::Focus::Password;
        view.load_input();
        view.ime_replace(None, "private", None, false, cx);
        view.reveal_held(true, cx);
        assert!(view.model.reveal);
    });
    cx.update(|window, cx| window.draw(cx));
    cx.run_until_parked();
    cx.deactivate_window();
    assert!(!card.read_with(&cx, |view, _| view.model.reveal));
}
