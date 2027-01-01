use super::*;

#[gpui::test]
fn fx_inactive_drive_native_frames_without_input(cx: &mut TestAppContext) {
    let (shell, _service, mut cx) = root_at(cx);
    native_frames(&mut cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    crate::g2::context_menus::element::PAINTED.with(|painted| painted.borrow_mut().clear());
    producer(&shell, &mut cx).update(&mut cx, |producer, cx| {
        producer.key_action("cursorLast", cx);
        producer.key_action("menu", cx);
    });
    cx.platform_window()
        .simulate_frame_request(gpui::RequestFrameOptions::default());
    cx.run_until_parked_with_frame();
    let painted = crate::g2::context_menus::element::PAINTED.with(|painted| painted.borrow().len());
    let before = shell.read_with(&cx, |shell, _| shell.presentation.activity.draws);
    native_frames(&mut cx);
    let draws = shell.read_with(&cx, |shell, _| shell.presentation.activity.draws) - before;
    assert_eq!(draws, 0, "the menu requests no follow-up animation frames");
    assert_eq!(
        menu_rows(&shell, &mut cx),
        ["open", "unmountVolume", "eject", "flashImage", "hideDevice"]
    );
    assert!(
        painted > 0,
        "device menu must paint without an input-rate bypass"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
