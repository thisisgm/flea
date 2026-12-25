use super::*;

#[gpui::test]
fn only_the_matching_discovery_reply_arms_the_next_scan(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    open(&entity, cx);
    let first = asked(&mut lines);
    entity.update_in(cx, |shell, _, _| {
        assert!(shell.menu.providers.localsend.cycle.is_none());
    });

    // A late answer from an older request cannot finish the current scan or schedule a timer.
    feed(cx, &entity, peers(first + 100, true, "", ""));
    entity.update_in(cx, |shell, _, _| {
        assert!(shell.menu.providers.sides[0].localsend_checking());
        assert!(shell.menu.providers.localsend.cycle.is_none());
    });

    feed(cx, &entity, peers(first, true, "", ""));
    entity.update_in(cx, |shell, _, _| {
        assert!(!shell.menu.providers.sides[0].localsend_checking());
        assert!(shell.menu.providers.localsend.cycle.is_some());
    });
}

#[gpui::test]
fn a_ready_refresh_keeps_the_device_rows_interactive(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    open(&entity, cx);
    let id = asked(&mut lines);
    feed(
        cx,
        &entity,
        format!(
            r#"{{"t":"localsendpeers","id":{id},"peers":[{{"name":"One","address":"10.0.0.1"}},{{"name":"Two","address":"10.0.0.2"}}],"reason":""}}"#
        ),
    );
    entity.update_in(cx, |shell, window, cx| {
        shell.localsend_look(cx);
        let card = &shell.menu.providers.localsend.model;
        assert_eq!(card.phase, Phase::Ready);
        assert!(card.phase.pickable());
        assert!(shell.localsend_key(&key("down"), window, cx));
        assert_eq!(shell.menu.providers.localsend.model.cursor, 1);
    });
}
