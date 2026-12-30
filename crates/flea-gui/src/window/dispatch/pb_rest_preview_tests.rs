//! Mounted flyout motion and rested Quick Look regressions, with the multi-selection preview suite.
use super::test_shell::{land, open_root};
use gpui::TestAppContext;

#[gpui::test]
fn pb_rest_closed_flyout_retires_on_frame_one(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", super::menus_tests::home(), 1);
    super::test_shell::set_cursor(&shell, &mut cx, 2);
    cx.simulate_keystrokes("c");
    super::menus_tests::answer(&shell, &mut cx, &[0o100644]);
    super::preview_tests::draw(&mut cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    shell.read_with(&cx, |shell, _| {
        assert_eq!(
            shell
                .menu
                .menu
                .borrow()
                .flyout
                .as_ref()
                .map(|flyout| flyout.action.as_str()),
            Some("copyAs")
        )
    });
    cx.simulate_keystrokes("escape");
    super::preview_tests::draw(&mut cx);
    assert!(
        shell.read_with(&cx, |shell, _| shell.menu.menu.borrow().flyout.is_none()),
        "the flyout is no longer interactive"
    );
    assert!(!shell.read_with(&cx, |shell, _| shell.menu.menu.borrow().opened()));
    assert!(cx.debug_bounds("menu-flyout-fade").is_none());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_rest_rest_builds_the_closed_quick_look_card_before_space(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            super::preview_tests::file("one.txt", "text-plain"),
            super::preview_tests::file("two.txt", "text-plain"),
        ],
        1,
    );
    assert!(
        shell.read_with(&cx, |shell, _| shell.quick_look.is_none()),
        "an initial non-Markdown row does not warm the card"
    );
    cx.simulate_keystrokes("down");
    cx.advance_clock(std::time::Duration::from_millis(1000));
    super::menus_tests::settle(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        let host = shell
            .quick_look
            .as_ref()
            .expect("the rested file builds the card closed");
        assert!(!host.view.read(cx).is_open());
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_rest_only_a_rested_picture_or_pdf_cursor_warms_the_worker(cx: &mut TestAppContext) {
    use crate::g2::quick_look_overlay::jail;

    let before = jail::warm_calls();
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            super::preview_tests::file("one.jpg", "image-x-generic"),
            super::preview_tests::file("two.jpg", "image-x-generic"),
            super::preview_tests::file("z.txt", "text-plain"),
            super::preview_tests::file("zz.pdf", "application-pdf"),
        ],
        1,
    );
    super::preview_tests::draw(&mut cx);
    let rest = std::time::Duration::from_millis;
    cx.advance_clock(rest(2000));
    cx.run_until_parked();
    assert_eq!(jail::warm_calls(), before, "untouched image");

    cx.simulate_keystrokes("down");
    super::preview_tests::draw(&mut cx);
    cx.advance_clock(rest(199));
    assert_eq!(jail::warm_calls(), before, "image before the rest deadline");

    cx.simulate_keystrokes("down");
    super::preview_tests::draw(&mut cx);
    cx.advance_clock(rest(1000));
    cx.run_until_parked();
    assert_eq!(jail::warm_calls(), before, "swept image and rested text");

    cx.simulate_keystrokes("up");
    super::preview_tests::draw(&mut cx);
    cx.advance_clock(rest(200));
    cx.run_until_parked();
    assert_eq!(jail::warm_calls(), before + 1, "rested image");

    for _ in 0..2 {
        cx.simulate_keystrokes("down");
        super::preview_tests::draw(&mut cx);
    }
    cx.advance_clock(rest(200));
    cx.run_until_parked();
    assert_eq!(jail::warm_calls(), before + 2, "rested PDF");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[path = "multi_select_preview_tests.rs"]
mod multi_select;
