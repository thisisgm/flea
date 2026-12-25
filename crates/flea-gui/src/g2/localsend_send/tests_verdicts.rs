use super::*;

#[gpui::test]
fn escape_while_sending_ends_the_job_the_backend_named(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    let request = sending(&mut lines, cx, &entity);
    feed(
        cx,
        &entity,
        format!(
            r#"{{"t":"roots","id":41,"job":true,"kind":"send","requestId":{request},"paths":[]}}"#
        ),
    );
    entity.update_in(cx, |shell, window, cx| {
        assert_eq!(shell.menu.providers.localsend.model.job, Some(41));
        shell.localsend_key(&key("escape"), window, cx);
    });
    let cancel = next(&mut lines, r#""op":"cancel""#);
    assert!(cancel.contains(r#""id":41"#));
    entity.update_in(cx, |shell, window, cx| {
        assert!(!shell.localsend_showing());
        assert!(shell.localsend_layer(window, cx).is_none());
        assert!(!shell.modal_card_holds_keyboard(cx));
    });
}

#[gpui::test]
fn cancel_before_roots_is_deferred_until_the_job_arrives(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    let request = sending(&mut lines, cx, &entity);
    entity.update_in(cx, |shell, window, cx| {
        shell.localsend_key(&key("escape"), window, cx);
        assert!(!shell.localsend_showing());
    });
    feed(
        cx,
        &entity,
        format!(
            r#"{{"t":"roots","id":41,"job":true,"kind":"send","requestId":{request},"paths":[]}}"#
        ),
    );
    let cancel = next(&mut lines, r#""op":"cancel""#);
    assert!(cancel.contains(r#""id":41"#));
    entity.update_in(cx, |shell, _, _| {
        assert!(!shell.localsend_showing());
    });
}

#[gpui::test]
fn a_verdict_closes_on_success_and_stays_red_on_failure(cx: &mut TestAppContext) {
    for (ok, showing) in [(true, false), (false, true)] {
        let (backend, mut lines) = Backend::test_lines();
        let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
        let request = sending(&mut lines, cx, &entity);
        feed(
            cx,
            &entity,
            format!(
                r#"{{"t":"localsendsent","id":{request},"ok":{ok},"reason":"the device declined"}}"#
            ),
        );
        entity.update_in(cx, |shell, window, cx| {
            assert_eq!(shell.localsend_showing(), showing, "ok={ok}");
            assert_eq!(shell.localsend_layer(window, cx).is_some(), showing);
            if showing {
                assert_eq!(shell.menu.providers.localsend.model.phase, Phase::Failed);
                assert!(shell.menu.providers.localsend.model.phase.urgent());
                shell.localsend_key(&key("enter"), window, cx);
                assert_eq!(shell.menu.providers.localsend.model.phase, Phase::Looking);
                shell.localsend_key(&key("escape"), window, cx);
                assert!(!shell.localsend_showing());
            }
        });
    }
}
