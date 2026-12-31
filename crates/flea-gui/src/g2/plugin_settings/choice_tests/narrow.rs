//! Tall stacked menu choice rows keep selection and chevron inside the keyboard viewport.
use super::{draw, drawn, index_of, plugin_from, EXAMPLE, PRESET};
use crate::g2::plugin_settings::{
    page::Key,
    page_tests::{english, go, listing, Recorder},
    seam::{PluginsWire, Tokens},
    view::PluginsPane,
};
use crate::list::bench;
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{point, px, size, Modifiers, ScrollDelta, ScrollEvent};
use std::{borrow::Cow, rc::Rc};

#[test]
fn tall_stacked_menu_row_keeps_selection_and_chevron_in_viewport_on_keyboard_navigation() {
    let huge_label = "Preset ".repeat(300);
    let long_desc = "word ".repeat(96);
    let long_tela = "abcdefghijklmno abcdefghijklmno abcdefghijklmno";
    let text = EXAMPLE
        .replace(
            r#""description": "File and folder icons from icon themes.""#,
            &format!(r#""description": "{}""#, long_desc.trim()),
        )
        .replace(
            r#""label": "Icon set""#,
            &format!(r#""label": "{}""#, huge_label.trim()),
        )
        .replace(r#""label": "Tela""#, &format!(r#""label": "{long_tela}""#));
    assert_ne!(text, EXAMPLE, "preset manifest fields were updated");
    let plugin = plugin_from(&text, Some(r#"{"preset":"papirus"}"#));
    let plugin_id = plugin.manifest.id.clone();

    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let wire = Rc::new(Recorder::default());
    let sent = wire.clone();
    let (pane, mut cx) = app.add_window_view(move |window, cx| {
        window.activate_window();
        let tokens = Tokens::interim(&crate::list::Palette::inherited(
            &window.text_style(),
            crate::palette::Theme::default(),
        ));
        let mut pane = PluginsPane::new(english(), sent as Rc<dyn PluginsWire>, tokens, 0., cx);
        pane.input_typeface = bench::bench_typeface().at_base(20);
        pane.pane_width = Some(302.);
        pane.focus_handle().clone().focus(window, cx);
        pane
    });
    cx.simulate_resize(size(px(302.), px(620.)));
    let id = wire.last_id();
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            pane.receive(&listing(id, vec![plugin]), cx);
            go(&mut pane.page, &wire, &plugin_id);
            pane.key(Key::Enter, cx);
        });
    });
    draw(&mut cx);

    let preset = index_of(&pane, &mut cx, PRESET);
    // Navigate via keyboard from above onto the tall Preset menu row so it lands at the foot.
    for _ in 0..10 {
        let cur = pane.read_with(&cx, |pane, _| pane.page().cursor());
        if cur == Some(preset) {
            break;
        }
        cx.simulate_keystrokes("down");
        draw(&mut cx);
    }
    assert_eq!(
        pane.read_with(&cx, |pane, _| pane.page().cursor()),
        Some(preset),
        "keyboard cursor landed on Preset row"
    );

    let selected_value = |pane: &gpui::Entity<PluginsPane>, cx: &mut gpui::VisualTestContext| {
        pane.read_with(cx, |pane, _| match &pane.page().rows()[preset] {
            Row::Choice { selected, .. } => selected.clone(),
            other => panic!("expected Row::Choice at {preset}, got {other:?}"),
        })
    };

    let assert_visible =
        |pane: &gpui::Entity<PluginsPane>, cx: &mut gpui::VisualTestContext, step: &str| {
            let frame = drawn(pane, cx, "pane").expect("pane bounds");
            let val = drawn(pane, cx, &format!("value:{preset}")).expect("menu value bounds");
            let trig = drawn(pane, cx, &format!("trigger:{preset}")).expect("menu trigger bounds");
            assert!(
                val.size.width > px(0.) && val.size.height > px(0.),
                "{step}: value box must be nonempty ({val:?})"
            );
            assert!(
                trig.size.width > px(0.) && trig.size.height > px(0.),
                "{step}: trigger box must be nonempty ({trig:?})"
            );
            assert!(
                val.top() >= frame.top() && val.bottom() <= frame.bottom(),
                "{step}: selected value {val:?} left viewport {frame:?}"
            );
            assert!(
                trig.top() >= frame.top() && trig.bottom() <= frame.bottom(),
                "{step}: menu chevron {trig:?} left viewport {frame:?}"
            );
            assert!(
                val.left() >= frame.left() && trig.right() <= frame.right(),
                "{step}: value/chevron overflowed horizontally ({val:?}, {trig:?} in {frame:?})"
            );
        };

    assert_eq!(selected_value(&pane, &mut cx), "papirus");
    assert_visible(&pane, &mut cx, "initial focus");

    // Step Right -> tela: verify wire request, deliver backend reply, check first changed frame AND settled frame.
    cx.simulate_keystrokes("right");
    assert!(
        wire.last().ends_with(r#""key":"preset","value":"tela"}"#),
        "Right must request tela: {}",
        wire.last()
    );
    let reply = listing(
        wire.last_id(),
        vec![plugin_from(&text, Some(r#"{"preset":"tela"}"#))],
    );
    cx.update(|_, cx| pane.update(cx, |pane, cx| pane.receive(&reply, cx)));
    draw(&mut cx);
    assert_eq!(selected_value(&pane, &mut cx), "tela");
    assert_visible(&pane, &mut cx, "after right reply (first changed frame)");
    draw(&mut cx);
    assert_visible(&pane, &mut cx, "after right reply (settled)");

    // Step Left -> papirus: verify wire request, deliver backend reply, check first frame AND settled frame.
    cx.simulate_keystrokes("left");
    assert!(
        wire.last()
            .ends_with(r#""key":"preset","value":"papirus"}"#),
        "Left must request papirus: {}",
        wire.last()
    );
    let back = listing(
        wire.last_id(),
        vec![plugin_from(&text, Some(r#"{"preset":"papirus"}"#))],
    );
    cx.update(|_, cx| pane.update(cx, |pane, cx| pane.receive(&back, cx)));
    draw(&mut cx);
    assert_eq!(selected_value(&pane, &mut cx), "papirus");
    assert_visible(&pane, &mut cx, "after left reply (first changed frame)");
    draw(&mut cx);
    assert_visible(&pane, &mut cx, "after left reply (settled)");

    // Wheel-scroll non-snapping control: scrolling away after settling must hold its offset across redraws.
    let before_wheel = pane.read_with(&cx, |pane, _| pane.scroll);
    assert!(
        before_wheel > 60.,
        "expected nonzero scroll at Preset foot, got {before_wheel}"
    );
    let center = drawn(&pane, &mut cx, "pane").expect("pane bounds").center();
    cx.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Lines(point(0., 4.)),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    draw(&mut cx);
    let after_wheel = pane.read_with(&cx, |pane, _| pane.scroll);
    assert!(
        after_wheel < before_wheel - 20.,
        "wheel scroll up must move scroll ({after_wheel} vs {before_wheel})"
    );
    draw(&mut cx);
    assert!(
        (pane.read_with(&cx, |pane, _| pane.scroll) - after_wheel).abs() <= 0.5,
        "wheel scroll must not snap back to focused row"
    );

    // Fresh keyboard navigation after wheel re-arms reveal and brings Preset back into view.
    cx.simulate_keystrokes("right");
    assert!(
        wire.last().ends_with(r#""key":"preset","value":"tela"}"#),
        "Right must request tela after wheel: {}",
        wire.last()
    );
    let reply_again = listing(
        wire.last_id(),
        vec![plugin_from(&text, Some(r#"{"preset":"tela"}"#))],
    );
    cx.update(|_, cx| pane.update(cx, |pane, cx| pane.receive(&reply_again, cx)));
    draw(&mut cx);
    assert_eq!(selected_value(&pane, &mut cx), "tela");
    assert_visible(&pane, &mut cx, "after fresh keyboard pick post-wheel");

    cx.update(|window, _| window.remove_window());
}

#[test]
fn wheel_before_delayed_choice_reply_preserves_scroll_offset() {
    let huge_label = "Preset ".repeat(300);
    let long_desc = "word ".repeat(96);
    let long_tela = "abcdefghijklmno abcdefghijklmno abcdefghijklmno";
    let text = EXAMPLE
        .replace(
            r#""description": "File and folder icons from icon themes.""#,
            &format!(r#""description": "{}""#, long_desc.trim()),
        )
        .replace(
            r#""label": "Icon set""#,
            &format!(r#""label": "{}""#, huge_label.trim()),
        )
        .replace(r#""label": "Tela""#, &format!(r#""label": "{long_tela}""#));
    let plugin = plugin_from(&text, Some(r#"{"preset":"papirus"}"#));
    let plugin_id = plugin.manifest.id.clone();

    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let wire = Rc::new(Recorder::default());
    let sent = wire.clone();
    let (pane, mut cx) = app.add_window_view(move |window, cx| {
        window.activate_window();
        let tokens = Tokens::interim(&crate::list::Palette::inherited(
            &window.text_style(),
            crate::palette::Theme::default(),
        ));
        let mut pane = PluginsPane::new(english(), sent as Rc<dyn PluginsWire>, tokens, 0., cx);
        pane.input_typeface = bench::bench_typeface().at_base(20);
        pane.pane_width = Some(302.);
        pane.focus_handle().clone().focus(window, cx);
        pane
    });
    cx.simulate_resize(size(px(302.), px(620.)));
    let id = wire.last_id();
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            pane.receive(&listing(id, vec![plugin]), cx);
            go(&mut pane.page, &wire, &plugin_id);
            pane.key(Key::Enter, cx);
        });
    });
    draw(&mut cx);

    let preset = index_of(&pane, &mut cx, PRESET);
    for _ in 0..10 {
        if pane.read_with(&cx, |pane, _| pane.page().cursor()) == Some(preset) {
            break;
        }
        cx.simulate_keystrokes("down");
        draw(&mut cx);
    }
    assert_eq!(
        pane.read_with(&cx, |pane, _| pane.page().cursor()),
        Some(preset)
    );

    let selected_value = |pane: &gpui::Entity<PluginsPane>, cx: &mut gpui::VisualTestContext| {
        pane.read_with(cx, |pane, _| match &pane.page().rows()[preset] {
            Row::Choice { selected, .. } => selected.clone(),
            other => panic!("expected Row::Choice at {preset}, got {other:?}"),
        })
    };

    for (key, target) in [("right", "tela"), ("left", "papirus")] {
        // Step key and hold the matching backend listing while the user scrolls away with the wheel.
        cx.simulate_keystrokes(key);
        draw(&mut cx);
        let expected_suffix = format!(r#""key":"preset","value":"{target}"}}"#);
        assert!(
            wire.last().ends_with(&expected_suffix),
            "{key} must request {target}: {}",
            wire.last()
        );
        let held_reply = listing(
            wire.last_id(),
            vec![plugin_from(
                &text,
                Some(&format!(r#"{{"preset":"{target}"}}"#)),
            )],
        );

        let before_wheel = pane.read_with(&cx, |pane, _| pane.scroll);
        assert!(
            before_wheel > 60.,
            "{key}/{target}: expected nonzero scroll at Preset foot, got {before_wheel}"
        );
        let center = drawn(&pane, &mut cx, "pane").expect("pane bounds").center();
        cx.simulate_event(ScrollEvent {
            position: center,
            delta: ScrollDelta::Lines(point(0., 4.)),
            modifiers: Modifiers::none(),
            ..Default::default()
        });
        draw(&mut cx);
        let saved_scroll = pane.read_with(&cx, |pane, _| pane.scroll);
        assert!(
            saved_scroll < before_wheel - 20.,
            "{key}/{target}: wheel up must move scroll ({saved_scroll} vs {before_wheel})"
        );
        assert_eq!(
            pane.read_with(&cx, |pane, _| pane.page().cursor()),
            Some(preset),
            "{key}/{target}: cursor stays on Preset"
        );

        // Ignored listing keys (Backspace, unbound printable q) must NOT undo wheel ownership.
        for ignored in ["backspace", "q"] {
            cx.simulate_keystrokes(ignored);
            draw(&mut cx);
            let before_receipt = pane.read_with(&cx, |pane, _| pane.scroll);
            assert!(
                (before_receipt - saved_scroll).abs() <= 0.5,
                "{key}/{target}: ignored key {ignored:?} undid wheel before receipt ({before_receipt} vs {saved_scroll})"
            );
        }

        // Deliver delayed listing reply: value updates, wheel offset stays within 0.5 px on first draw and settled.
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.receive(&held_reply, cx)));
        cx.update(|window, cx| window.draw(cx));
        assert_eq!(selected_value(&pane, &mut cx), target);
        let first_draw = pane.read_with(&cx, |pane, _| pane.scroll);
        assert!(
            (first_draw - saved_scroll).abs() <= 0.5,
            "{key}/{target}: delayed reply undid wheel on first draw ({first_draw} vs {saved_scroll})"
        );
        draw(&mut cx);
        let settled = pane.read_with(&cx, |pane, _| pane.scroll);
        assert!(
            (settled - saved_scroll).abs() <= 0.5,
            "{key}/{target}: delayed reply undid wheel after settling ({settled} vs {saved_scroll})"
        );
    }

    // Subsequent deliberate Right re-arms follow and brings Preset back into view.
    let wheeled_scroll = pane.read_with(&cx, |pane, _| pane.scroll);
    cx.simulate_keystrokes("right");
    assert!(
        wire.last().ends_with(r#""key":"preset","value":"tela"}"#),
        "deliberate Right must request tela after ignored keys: {}",
        wire.last()
    );
    let reply_after = listing(
        wire.last_id(),
        vec![plugin_from(&text, Some(r#"{"preset":"tela"}"#))],
    );
    cx.update(|_, cx| pane.update(cx, |pane, cx| pane.receive(&reply_after, cx)));
    draw(&mut cx);
    assert_eq!(selected_value(&pane, &mut cx), "tela");
    let revealed = pane.read_with(&cx, |pane, _| pane.scroll);
    assert!(
        revealed > wheeled_scroll + 20.,
        "deliberate Right must re-arm reveal ({revealed} vs {wheeled_scroll})"
    );
    let frame = drawn(&pane, &mut cx, "pane").expect("pane bounds");
    let val = drawn(&pane, &mut cx, &format!("value:{preset}")).expect("menu value bounds");
    let trig = drawn(&pane, &mut cx, &format!("trigger:{preset}")).expect("menu trigger bounds");
    assert!(
        val.top() >= frame.top()
            && val.bottom() <= frame.bottom()
            && trig.top() >= frame.top()
            && trig.bottom() <= frame.bottom(),
        "deliberate Right must reveal Preset value {val:?} and trigger {trig:?} in {frame:?}"
    );

    cx.update(|window, _| window.remove_window());
}
