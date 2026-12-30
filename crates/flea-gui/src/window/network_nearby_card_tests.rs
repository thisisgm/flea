use super::*;

#[gpui::test]
fn nearby_from_add_card_routes_arrows_enter_and_escape_to_the_top_menu(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, mut lines) = open(recorder.clone(), cx);
    tick(&shell, &mut cx, false);
    press_plus(&shell, &mut cx);
    let card = card(&shell, &mut cx);
    let discover = |cx: &mut VisualTestContext| {
        card.update(cx, |card, _| card.model.focus = Focus::Discover);
        cx.simulate_keystrokes("enter");
        assert!(menu_open(&shell, cx));
    };
    let reply = |cx: &mut VisualTestContext, id: usize| {
        let line = FOUND.replace(r#""id":1"#, &format!(r#""id":{id}"#));
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(0, BackendEvent::Producer(line), window, cx)
            });
        });
        frame(cx);
    };

    discover(&mut cx);
    reply(&mut cx, 1);
    cx.simulate_keystrokes("down up down enter");
    assert!(!menu_open(&shell, &mut cx));
    assert_eq!(nearby_lines(&mut lines[0]), [nearby::request("start", 1)]);
    let picked = card.read_with(&cx, |card, _| {
        assert!(card.model.opened);
        assert_eq!(card.model.form.host, "east.tail.ts.net");
        assert!(!card.model.connecting);
        card.model.form.clone()
    });

    discover(&mut cx);
    reply(&mut cx, 2);
    cx.simulate_keystrokes("escape");
    assert!(!menu_open(&shell, &mut cx));
    assert_eq!(nearby_lines(&mut lines[0]), [nearby::request("start", 2)]);
    card.read_with(&cx, |card, _| {
        assert!(card.model.opened);
        assert_eq!(card.model.form, picked);
    });

    // Enter can reach Discover again only if Escape returned focus to the existing card.
    discover(&mut cx);
    cx.simulate_keystrokes("escape");
    reply(&mut cx, 3);
    assert!(!menu_open(&shell, &mut cx));
    assert_eq!(
        nearby_lines(&mut lines[0]),
        [nearby::request("start", 3), nearby::request("stop", 3)]
    );
    card.read_with(&cx, |card, _| {
        assert!(card.model.opened);
        assert_eq!(card.model.form, picked);
    });
    assert!(recorder.mounts().is_empty());
}
