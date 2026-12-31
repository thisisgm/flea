//! Tall stacked menu choice rows keep selection and chevron inside the keyboard viewport.
use super::{draw, drawn, index_of, plugin_from, EXAMPLE, PRESET};
use crate::g2::plugin_settings::{
    page::Key,
    page_tests::{english, go, listing, Recorder},
    seam::{PluginsWire, Tokens},
    view::PluginsPane,
};
use crate::list::bench;
use gpui::{px, size};
use std::{borrow::Cow, rc::Rc};

#[test]
fn tall_stacked_menu_row_keeps_selection_and_chevron_in_viewport_on_keyboard_navigation() {
    let huge_label = "Preset ".repeat(300);
    let text = EXAMPLE.replace(
        r#""label": "Icon set""#,
        &format!(r#""label": "{}""#, huge_label.trim()),
    );
    assert_ne!(text, EXAMPLE, "preset field label was replaced");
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
    // Navigate via keyboard from above onto the tall Preset menu row.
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

    let assert_visible =
        |pane: &gpui::Entity<PluginsPane>, cx: &mut gpui::VisualTestContext, step: &str| {
            let frame = drawn(pane, cx, "pane").expect("pane bounds");
            let val = drawn(pane, cx, &format!("value:{preset}")).expect("menu value bounds");
            let trig = drawn(pane, cx, &format!("trigger:{preset}")).expect("menu trigger bounds");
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

    assert_visible(&pane, &mut cx, "initial focus");

    // Step selection right and left via keyboard and verify selection + chevron stay inside viewport.
    cx.simulate_keystrokes("right");
    draw(&mut cx);
    assert_visible(&pane, &mut cx, "after right step");

    cx.simulate_keystrokes("left");
    draw(&mut cx);
    assert_visible(&pane, &mut cx, "after left step");

    cx.update(|window, _| window.remove_window());
}
