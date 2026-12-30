use super::*;

#[gpui::test]
fn st2_gui_view_a_click_opens_a_row_and_a_click_on_its_box_only_toggles(cx: &mut TestAppContext) {
    let (entity, wire, _, mut cx) = pane(cx);
    cx.update(|_, cx| entity.update(cx, |pane, cx| pane.receive(&listing(1, builtins("{}")), cx)));
    draw(&mut cx);
    let toggle = entity.read_with(&cx, |pane, _| {
        let row = pane
            .page
            .rows()
            .iter()
            .position(|row| row.id() == "flea.localsend")
            .unwrap();
        pane.probe
            .bounds(&format!("fact-test:{row}:3"))
            .unwrap()
            .center()
    });
    let y = toggle.y;
    cx.simulate_click(toggle, Modifiers::none());
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"disable","id":2,"plugin":"flea.localsend","expectedIdentity":"builtin"}"#
    );
    assert_eq!(
        title(&entity, &mut cx),
        "Plugins",
        "the box toggles without opening the page"
    );
    cx.simulate_click(point(px(100.), y), Modifiers::none());
    assert_eq!(
        title(&entity, &mut cx),
        "LocalSend",
        "the rest of the row opens its page"
    );
}
