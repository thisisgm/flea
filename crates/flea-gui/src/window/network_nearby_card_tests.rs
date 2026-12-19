use super::*;

#[gpui::test]
fn the_add_card_can_discover_hosts_without_the_legacy_auto_discovery_setting(
    cx: &mut TestAppContext,
) {
    let recorder = Rc::new(Recorder::default());
    let (shell, cx, mut lines) = open(recorder.clone(), cx);
    tick(&shell, cx, false);
    press_plus(&shell, cx);
    let card = card(&shell, cx);
    card.update(cx, |card, _| card.model.focus = Focus::Discover);
    cx.simulate_keystrokes("enter");
    assert!(menu_open(&shell, cx));
    assert!(card.read_with(cx, |card, _| card.model.opened));
    assert_eq!(nearby_lines(&mut lines[0]), [nearby::request("start", 1)]);
    assert!(recorder.mounts().is_empty());
}
