use super::*;
use flea::ui_logic_send_share::providers::Role;

#[gpui::test]
fn a_backend_that_goes_away_takes_the_card_with_it(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    open(&entity, cx);
    asked(&mut lines);
    entity.update_in(cx, |shell, _, cx| {
        assert!(shell.localsend_showing());
        shell.localsend_backend_gone(1, cx);
        assert!(shell.localsend_showing());
        shell.localsend_backend_gone(0, cx);
        assert!(!shell.localsend_showing());
    });
}

#[gpui::test]
fn a_missing_cli_is_a_refusal_not_an_endless_look(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| {
        let mut shell = seeded(backend, cx);
        let facts = Facts {
            installed: vec![Role::LocalSend],
            localsend_command: String::new(),
            localsend_reason: "localsend-cli is not installed.".into(),
            ..Facts::default()
        };
        shell.menu.providers.sides[0].menu_opened(&Pipe(None), &facts, None, &[], 0);
        shell
    });
    open(&entity, cx);
    entity.update_in(cx, |shell, _, _| {
        assert!(shell.localsend_showing());
        assert_eq!(shell.menu.providers.localsend.model.phase, Phase::Refused);
        assert!(shell
            .menu
            .providers
            .localsend
            .model
            .caption(&shell.locale.catalog)
            .contains("localsend-cli is not installed."));
    });
    assert!(asks(&mut lines).is_none(), "a missing CLI asked discovery");
    breathe(cx);
    assert!(
        asks(&mut lines).is_none(),
        "a refusal scheduled another look"
    );
}
