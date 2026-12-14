//! The toolbar sidebar button: shown and pinning only while Auto-hide is on.
use super::*;

#[gpui::test]
fn sidebar_toolbar_button_shows_and_pins_only_while_autohide_is_on(cx: &mut TestAppContext) {
    let (shell, cx) = open(true, cx);
    let click_sidebar = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        let centre = ipc(shell, "chromeButtonCentre", &["sidebar"], cx);
        let parts: Vec<f32> = centre
            .stdout
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        assert_eq!(parts.len(), 2, "sidebar button must have drawn centre");
        let at = point(px(parts[0]), px(parts[1]));
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        frame(cx);
    };
    let sidebar_ink = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            let ink = chrome.frame.borrow().controls[crate::path::chrome::SIDEBAR].mark_ink;
            ink.expect("sidebar mark drawn")
        })
    };

    // 1. Auto-hide ON: starts collapsed, button pins/docks open and keeps it open across mouse move & unrelated settings updates.
    shell.update(cx, |shell, cx| {
        shell.rail_state(
            &jsondoc::parse(r#"{"places":{"autoHide":true,"sidebarWidth":256}}"#).unwrap(),
            cx,
        )
    });
    frame(cx);
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(s.get("hidden").and_then(jsondoc::Json::as_bool), Some(true));
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(0.));

    click_sidebar(&shell, cx);
    cx.simulate_mouse_move(point(px(500.), px(100.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(
        crate::rail::SETTLE_MS + crate::rail::CLOSE_MS,
    ));
    frame(cx);
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        s.get("hidden").and_then(jsondoc::Json::as_bool),
        Some(false)
    );
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(256.));

    // Unrelated setting write through change_settings must not unpin the sidebar.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(jsondoc::parse(r#"{"hidden":true}"#).unwrap(), window, cx);
        });
    });
    frame(cx);
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        s.get("hidden").and_then(jsondoc::Json::as_bool),
        Some(false)
    );
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(256.));

    // Switching Auto-hide off and back on through change_settings must clear the old pin.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                jsondoc::parse(r#"{"places":{"autoHide":false}}"#).unwrap(),
                window,
                cx,
            );
            shell.change_settings(
                jsondoc::parse(r#"{"places":{"autoHide":true}}"#).unwrap(),
                window,
                cx,
            );
        });
    });
    frame(cx);
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(s.get("hidden").and_then(jsondoc::Json::as_bool), Some(true));
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(0.));

    // Pin again, then verify a second click collapses it back to overlay; the mark repaints each time.
    let resting = sidebar_ink(&shell, cx);
    click_sidebar(&shell, cx);
    assert_ne!(sidebar_ink(&shell, cx), resting, "a pinned toggle repaints");
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        s.get("hidden").and_then(jsondoc::Json::as_bool),
        Some(false)
    );
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(256.));

    click_sidebar(&shell, cx);
    assert_eq!(
        sidebar_ink(&shell, cx),
        resting,
        "a released toggle repaints"
    );
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(s.get("hidden").and_then(jsondoc::Json::as_bool), Some(true));
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(0.));

    // Auto-hide hover peek still works after collapsing.
    cx.simulate_mouse_move(point(px(5.), px(100.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(
        crate::rail::DWELL_MS + crate::rail::OPEN_MS,
    ));
    frame(cx);
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        s.get("hidden").and_then(jsondoc::Json::as_bool),
        Some(false)
    );
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(0.));

    // 2. Auto-hide OFF: the toolbar stays as it was, with no sidebar button.
    shell.update(cx, |shell, cx| {
        shell.rail_state(
            &jsondoc::parse(r#"{"places":{"autoHide":false,"rail":"shown","sidebarWidth":256}}"#)
                .unwrap(),
            cx,
        )
    });
    frame(cx);
    assert_eq!(
        ipc(&shell, "chromeButtonCentre", &["sidebar"], cx)
            .stdout
            .trim(),
        "",
        "the sidebar button only shows while Auto-hide is on"
    );
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        s.get("hidden").and_then(jsondoc::Json::as_bool),
        Some(false)
    );
    assert_eq!(s.get("inset").and_then(jsondoc::Json::as_f64), Some(256.));
}

#[gpui::test]
fn sidebar_toolbar_button_pins_a_hidden_rail_at_its_saved_width(cx: &mut TestAppContext) {
    let (shell, cx) = open(true, cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                jsondoc::parse(r#"{"places":{"rail":"hidden","sidebarWidth":256}}"#).unwrap(),
                window,
                cx,
            );
            shell.change_settings(
                jsondoc::parse(r#"{"places":{"autoHide":true}}"#).unwrap(),
                window,
                cx,
            );
        });
    });
    frame(cx);
    let centre = ipc(&shell, "chromeButtonCentre", &["sidebar"], cx).stdout;
    let parts: Vec<f32> = centre
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(
        parts.len(),
        2,
        "Auto-hide on a hidden rail still offers the button"
    );
    let at = point(px(parts[0]), px(parts[1]));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    let s = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        s.get("hidden").and_then(jsondoc::Json::as_bool),
        Some(false)
    );
    assert_eq!(
        s.get("inset").and_then(jsondoc::Json::as_f64),
        Some(256.),
        "the pinned rail takes its saved width, not the hidden rail's zero"
    );
}
