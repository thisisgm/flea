use crate::{
    backend::Backend,
    g2::send_share::{join::Pipe, seams::Action},
    state::tests::shell_with,
};
use flea::ui_logic_send_share::providers::Facts;
use gpui::TestAppContext;

#[gpui::test]
fn an_open_card_does_not_hide_other_providers_footer_errors(cx: &mut TestAppContext) {
    let (backend, _lines) = Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    shell.update_in(cx, |shell, window, cx| {
        let facts = Facts {
            localsend_command: "/usr/bin/localsend-cli".into(),
            ..Facts::default()
        };
        shell.menu.providers.sides[0].menu_opened(&Pipe(None), &facts, None, &[], 0);
        shell.localsend_open(0, &["/files/a.txt".into()], window, cx);
        shell.provider_actions_card(
            0,
            vec![Action::Say("LocalSend card caption".into(), false)],
            window,
            cx,
        );
        shell.provider_actions(
            0,
            vec![Action::Say("Taildrop send failed".into(), true)],
            window,
            cx,
        );
        let errors = shell.status_messages(cx, |messages, _| {
            messages
                .errors()
                .iter()
                .map(|error| error.text.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(errors, ["Taildrop send failed"]);
    });
}
