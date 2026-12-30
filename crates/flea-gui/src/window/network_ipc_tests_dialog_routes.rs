use super::*;

#[gpui::test]
fn the_add_share_card_takes_typed_text_through_the_window(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    cx.simulate_resize(size(px(1100.), px(700.)));
    frame(&mut cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.network_add(0, window, cx)));
    frame(&mut cx);
    assert_eq!(call(&shell, "networkFocus", &[], &mut cx), "Host");
    let hidden = call(&shell, "showHidden", &[], &mut cx);
    // Each key goes down through the window's key handler, then its text reaches the focused field through IME.
    cx.simulate_keystrokes("n a s . l o c a l");
    frame(&mut cx);
    let view = card(&shell, &mut cx);
    let host = cx.update(|_, cx| view.read(cx).model.form.host.clone());
    assert_eq!(
        host, "nas.local",
        "the typed host lands in the focused field"
    );
    assert_eq!(
        call(&shell, "showHidden", &[], &mut cx),
        hidden,
        "a typed . never reaches the listing's toggleHidden while the card holds the keyboard"
    );
}

#[gpui::test]
fn uishfix_p2f_dialog_open_tracks_the_mounted_network_card(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    assert_eq!(call(&shell, "dialogOpen", &[], &mut cx), "false");
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.network_add(0, window, cx)));
    frame(&mut cx);
    assert_eq!(call(&shell, "dialogOpen", &[], &mut cx), "true");
    let view = card(&shell, &mut cx);
    cx.update(|_, cx| view.update(cx, |card, cx| card.close(cx)));
    frame(&mut cx);
    assert_eq!(call(&shell, "dialogOpen", &[], &mut cx), "false");
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.network_add(0, window, cx)));
    frame(&mut cx);
    assert_eq!(call(&shell, "dialogOpen", &[], &mut cx), "true");
    cx.update(|_, cx| shell.update(cx, |shell, _| shell.rail = None));
    assert_eq!(call(&shell, "dialogOpen", &[], &mut cx), "false");
}
