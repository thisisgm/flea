use super::*;

#[gpui::test]
fn review_u08_r1_cursor_keeps_place_identity_after_source_replacement(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    rows(&shell, vec![row("A", "/a"), row("B", "/b")], &mut cx);
    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    cx.simulate_keystrokes("down");
    frame(&mut cx);
    assert_eq!(ipc(&shell, "railLabel", &["1"], &mut cx).stdout.trim(), "B");
    rows(
        &shell,
        vec![row("X", "/x"), row("A", "/a"), row("B", "/b")],
        &mut cx,
    );
    let cursor = ipc(&shell, "railCursor", &[], &mut cx)
        .stdout
        .trim()
        .to_owned();
    assert_eq!(
        ipc(&shell, "railLabel", &[&cursor], &mut cx).stdout.trim(),
        "B",
        "an insertion above B must not retarget the keyboard to A"
    );
}

#[gpui::test]
fn review_u08_r1_editor_click_never_activates_its_share(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    let share = RailEntry {
        group: Group::Network,
        kind: Kind::Share,
        label: "NAS".into(),
        uri: "smb://nas/share".into(),
        glyph: "server",
        ..RailEntry::default()
    };
    rows(&shell, vec![share], &mut cx);
    let heard = Rc::new(RefCell::new(Vec::<Request>::new()));
    let sink = heard.clone();
    cx.update(|_, cx| {
        cx.subscribe(&shell, move |_, request: &Request, _| {
            sink.borrow_mut().push(request.clone())
        })
        .detach()
    });
    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    cx.simulate_keystrokes("f2");
    frame(&mut cx);
    let centre = producer(&shell, &mut cx).read_with(&cx, |producer, _| {
        let laid = producer.laid.borrow();
        let editor = laid.row(0).unwrap().editor.unwrap();
        point(
            px(editor.x + editor.width / 2.),
            px(editor.y + editor.height / 2.),
        )
    });
    heard.borrow_mut().clear();
    cx.simulate_mouse_move(centre, None, Modifiers::none());
    cx.simulate_mouse_down(centre, MouseButton::Left, Modifiers::none());
    frame(&mut cx);
    assert!(
        !heard
            .borrow()
            .iter()
            .any(|request| matches!(request.event, Event::Activate(_))),
        "clicking the rename field emitted remote activation: {:?}",
        heard.borrow()
    );
}

#[gpui::test]
fn review_u08_r1_recent_completion_keeps_origin_pane(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    shell.update(&mut cx, |shell, cx| {
        shell.view = crate::window::startup::View::Dual;
        shell.panes[1] = Some(crate::window::pane::PaneHost::new(
            "/right".into(),
            None,
            620.,
            &shell.locale,
        ));
        let producer = shell.rail.as_ref().unwrap().places.clone();
        producer.update(cx, |producer, cx| {
            producer.read_recent(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/src/g2/rail_places/recent-fixture.xbel"
                )
                .into(),
                cx,
            )
        });
        shell.focus_pane(1, cx);
    });
    cx.run_until_parked();
    frame(&mut cx);
    let (left, right) = shell.read_with(&cx, |shell, _| {
        (
            shell.panes[0].as_ref().unwrap().recent.on,
            shell.panes[1].as_ref().unwrap().recent.on,
        )
    });
    assert!(left, "Recent started on the left and must complete there");
    assert!(
        !right,
        "Recent started on the left but was applied to the right"
    );
}

#[gpui::test]
fn review_u08_r1_current_place_keeps_deepest_ancestor_highlight(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    rows(
        &shell,
        vec![
            row("Home", "/home/test"),
            row("Documents", "/home/test/Documents"),
        ],
        &mut cx,
    );
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().path = "/home/test/Documents/child".into();
    });
    frame(&mut cx);
    let lit = producer(&shell, &mut cx).read_with(&cx, |producer, _| producer.model.borrow().lit);
    assert_eq!(
        lit,
        Some(1),
        "the deepest containing place must remain lit inside a child directory"
    );
}
