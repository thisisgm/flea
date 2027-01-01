//! Plugin dialog tooltip occlusion, viewport-bounded long-label elision, and bottom-edge flip.
use super::{
    field_edit_tests::greeter,
    page::Card,
    page_tests::{english, listing, Recorder},
    seam::Tokens,
    view::PluginsPane,
};
use crate::g2::settings_pages::{Facts, MemoryStore, Panel, SettingsView};
use flea::jsondoc::{self, Json};
use flea::ui_logic_plugin_settings::{schema::Value, wire::Plugin};
use gpui::{
    point, px, size, AppContext, Bounds, Entity, Modifiers, Pixels, TestAppContext,
    VisualTestContext,
};
use std::{rc::Rc, time::Duration};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx));
}

fn mounted_with(
    cx: &mut TestAppContext,
    plugin_data: Plugin,
    text_size: u32,
    mirrored: bool,
) -> (Entity<SettingsView>, Entity<PluginsPane>, VisualTestContext) {
    let wire = Rc::new(Recorder::default());
    let (view, mut cx) = cx.add_window_view(move |window, cx| {
        window.activate_window();
        window.set_layout_mirrored(mirrored);
        let tokens = Tokens::interim(&crate::list::Palette::inherited(
            &window.text_style(),
            crate::palette::Theme::default(),
        ));
        let face = crate::list::Typeface::omarchy_default().at_base(text_size);
        cx.set_global(face.clone());
        let plugin = cx.new(|cx| {
            let mut pane = PluginsPane::new(english(), wire, tokens, 8., cx);
            pane.input_typeface = face.clone();
            pane
        });
        plugin.update(cx, |pane, cx| {
            pane.receive(&listing(1, vec![plugin_data]), cx)
        });
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(flea::jsondoc::parse("{}").unwrap())),
            Facts::default(),
            english(),
        );
        panel.show_section("plugins");
        let mut view = SettingsView::new(panel, cx);
        view.typeface = face;
        view.plugins = Some(plugin);
        window.focus(&view.focus, cx);
        view
    });
    draw(&mut cx);
    let plugin = view.read_with(&cx, |view, _| view.plugins.clone().unwrap());
    (view, plugin, cx)
}

fn open_greeter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("j enter");
    draw(cx);
}

fn stepper_bounds(
    plugin: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    plugin.read_with(cx, |pane, _| {
        let index = pane
            .page()
            .rows()
            .iter()
            .position(|row| row.id() == "mtorvik.greeter:times")
            .expect("times row");
        // Row::Number children: optional slot (if gutter), label, minus, value, plus.
        let mut parts = Vec::new();
        for part in 0..8 {
            if let Some(bounds) = pane.probe.bounds(&format!("fact-test:{index}:{part}")) {
                parts.push(bounds);
            }
        }
        let len = parts.len();
        assert!(len >= 4, "expected number row parts, got {len}");
        (parts[len - 3], parts[len - 1])
    })
}

fn hover_pos(
    cx: &mut VisualTestContext,
    logical: gpui::Point<Pixels>,
    mirrored: bool,
) -> gpui::Point<Pixels> {
    if !mirrored {
        return logical;
    }
    let width = cx.update(|window, _| window.viewport_size().width);
    point(width - logical.x, logical.y)
}

#[gpui::test]
fn open_plugin_dialog_suppresses_and_retires_dimmed_tooltips(cx: &mut TestAppContext) {
    let mut g = greeter(true);
    for (k, v) in &mut g.settings {
        if k.as_str() == "times" {
            *v = Value::Int(2);
        }
    }
    let (view, plugin, mut cx) = mounted_with(cx, g, 14, false);
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(&mut cx);
    open_greeter(&mut cx);
    // Focus the Greeting row (one below enabled).
    cx.simulate_keystrokes("j");
    draw(&mut cx);

    let close = view.read_with(&cx, |view, _| view.probe.bounds("close").unwrap());
    let (minus, plus) = stepper_bounds(&plugin, &mut cx);

    // 1. Visible tip before modal opens must be retired immediately when Edit card opens.
    cx.simulate_mouse_move(close.center(), None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(700));
    draw(&mut cx);
    assert!(cx.debug_bounds("flea-tip Close").is_some());

    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    assert!(matches!(
        plugin.read_with(&cx, |p, _| p.page().card().clone()),
        Card::Edit { .. }
    ));
    assert!(
        cx.debug_bounds("flea-tip Close").is_none(),
        "visible Close tip must retire when plugin edit card opens"
    );

    // 2. Hovering dimmed Settings Close and both steppers while Edit card is open must not draw tips.
    for (name, pos) in [
        ("close", close.center()),
        ("minus", minus.center()),
        ("plus", plus.center()),
    ] {
        cx.simulate_mouse_move(pos, None, Modifiers::none());
        cx.advance_clock(Duration::from_millis(700));
        draw(&mut cx);
        assert!(
            matches!(
                plugin.read_with(&cx, |p, _| p.page().card().clone()),
                Card::Edit { .. }
            ),
            "edit card stays open over {name}"
        );
        assert!(
            cx.debug_bounds("flea-tip Close").is_none(),
            "no Close tip over {name}"
        );
        assert!(
            cx.debug_bounds("flea-tip Decrease Times").is_none(),
            "no minus tip over {name}"
        );
        assert!(
            cx.debug_bounds("flea-tip Increase Times").is_none(),
            "no plus tip over {name}"
        );
    }

    // 3. Pending (mid-dwell) tip before modal opens must not fire after modal opens.
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert_eq!(
        plugin.read_with(&cx, |p, _| p.page().card().clone()),
        Card::None
    );
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    draw(&mut cx);
    cx.simulate_mouse_move(close.center(), None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(250));
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    cx.advance_clock(Duration::from_millis(600));
    draw(&mut cx);
    assert!(
        cx.debug_bounds("flea-tip Close").is_none(),
        "pending tip must not fire over open modal"
    );

    // 4. After dismissing the modal, normal hover tooltips return cleanly.
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    draw(&mut cx);
    cx.simulate_mouse_move(close.center(), None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(700));
    draw(&mut cx);
    assert!(
        cx.debug_bounds("flea-tip Close").is_some(),
        "Close tip restored"
    );
    cx.simulate_mouse_move(minus.center(), None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(700));
    draw(&mut cx);
    assert!(
        cx.debug_bounds("flea-tip Decrease Times").is_some(),
        "stepper tip restored"
    );
}

fn greeter_with_label(label: &str) -> Plugin {
    let mut g = greeter(true);
    for setting in &mut g.manifest.schema {
        if setting.key == "times" {
            setting.label = label.to_owned();
        }
    }
    for (k, v) in &mut g.settings {
        if k.as_str() == "times" {
            *v = Value::Int(2);
        }
    }
    g
}

fn assert_stepper_a11y(cx: &mut VisualTestContext, label: &str, mirrored: bool) {
    let (dec, inc) = (format!("Decrease {label}"), format!("Increase {label}"));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        for expected in [&dec, &inc] {
            assert!(
                nodes.iter().any(|(_, n)| {
                    n.get("aria")
                        .and_then(|a| a.get("label"))
                        .and_then(Json::as_str)
                        == Some(expected.as_str())
                }),
                "full accessible name missing (mirrored={mirrored})"
            );
        }
    });
}

fn hover_tip(
    cx: &mut VisualTestContext,
    target: Bounds<Pixels>,
    mirrored: bool,
    selector: &str,
) -> Bounds<Pixels> {
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    draw(cx);
    let at = hover_pos(cx, target.center(), mirrored);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(700));
    draw(cx);
    cx.update(|window, _| window.debug_bounds(selector))
        .unwrap_or_else(|| panic!("missing tooltip (mirrored={mirrored})"))
}

#[gpui::test]
fn long_plugin_stepper_tooltip_stays_within_viewport_in_ltr_and_rtl(cx: &mut TestAppContext) {
    const LONG_W: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    assert_eq!(LONG_W.len(), 160);
    let (dec_sel, inc_sel) = (
        format!("flea-tip Decrease {LONG_W}"),
        format!("flea-tip Increase {LONG_W}"),
    );
    for mirrored in [false, true] {
        let (_view, plugin, mut cx) = mounted_with(cx, greeter_with_label(LONG_W), 20, mirrored);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(560.), px(720.)));
        draw(&mut cx);
        open_greeter(&mut cx);
        let (minus, plus) = stepper_bounds(&plugin, &mut cx);
        let viewport = cx.update(|window, _| window.viewport_size());
        assert_stepper_a11y(&mut cx, LONG_W, mirrored);
        for (target, selector) in [(minus, dec_sel.as_str()), (plus, inc_sel.as_str())] {
            let tip = hover_tip(&mut cx, target, mirrored, selector);
            assert!(
                tip.left() >= px(0.) && tip.right() <= viewport.width,
                "plate escaped horizontal viewport (mirrored={mirrored}): tip={tip:?} viewport={viewport:?}"
            );
            assert!(
                tip.top() >= px(0.) && tip.bottom() <= viewport.height,
                "plate escaped vertical viewport (mirrored={mirrored}): tip={tip:?} viewport={viewport:?}"
            );
            assert!(
                tip.size.height < px(52.),
                "plate must stay single-line elided (mirrored={mirrored}): {tip:?}"
            );
        }
    }
}

#[gpui::test]
fn hard_line_breaks_in_plugin_stepper_tooltip_normalize_to_single_line(cx: &mut TestAppContext) {
    let (_v0, p0, mut cx0) = mounted_with(cx, greeter_with_label("A B"), 20, false);
    cx0.simulate_resize(size(px(560.), px(720.)));
    draw(&mut cx0);
    open_greeter(&mut cx0);
    let (m0, _) = stepper_bounds(&p0, &mut cx0);
    let single_h = hover_tip(&mut cx0, m0, false, "flea-tip Decrease A B")
        .size
        .height;

    let lines64 = (0..64)
        .map(|i| format!("L{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    for label in ["A\nB", lines64.as_str()] {
        let dec = format!("flea-tip Decrease {label}");
        let inc = format!("flea-tip Increase {label}");
        for mirrored in [false, true] {
            let (_v, plugin, mut cx) = mounted_with(cx, greeter_with_label(label), 20, mirrored);
            cx.simulate_accessibility_activation();
            cx.simulate_resize(size(px(560.), px(720.)));
            draw(&mut cx);
            open_greeter(&mut cx);
            let (minus, plus) = stepper_bounds(&plugin, &mut cx);
            let vp = cx.update(|window, _| window.viewport_size());
            assert_stepper_a11y(&mut cx, label, mirrored);
            for (target, sel) in [(minus, dec.as_str()), (plus, inc.as_str())] {
                let tip = hover_tip(&mut cx, target, mirrored, sel);
                assert!((tip.size.height - single_h).abs() <= px(1.), "{tip:?}");
                assert!(tip.left() >= px(0.) && tip.right() <= vp.width, "{tip:?}");
                assert!(tip.top() >= px(0.) && tip.bottom() <= vp.height, "{tip:?}");
            }
        }
    }
}

#[gpui::test]
fn bottom_edge_plugin_stepper_flips_above_control_without_overlap(cx: &mut TestAppContext) {
    let mut g = greeter(true);
    for (k, v) in &mut g.settings {
        if k.as_str() == "times" {
            *v = Value::Int(2);
        }
    }
    let (_view, plugin, mut cx) = mounted_with(cx, g, 14, false);
    cx.simulate_resize(size(px(900.), px(420.)));
    draw(&mut cx);
    open_greeter(&mut cx);
    let (minus, _) = stepper_bounds(&plugin, &mut cx);
    // Size the window so the unclipped stepper sits 18 px from the bottom viewport edge, forcing upward flip.
    let short_h = (f32::from(minus.bottom())
        - f32::from(plugin.read_with(&cx, |p, _| p.probe.bounds("pane").unwrap().top()))
        + 56.)
        .ceil();
    cx.simulate_resize(size(px(900.), px(short_h)));
    draw(&mut cx);
    let (minus, pane) = (
        stepper_bounds(&plugin, &mut cx).0,
        plugin.read_with(&cx, |p, _| p.probe.bounds("pane").unwrap()),
    );
    let shift = f32::from(minus.bottom() - (pane.bottom() - px(2.)));
    plugin.update(&mut cx, |pane, cx| {
        pane.scroll = (pane.scroll + shift).max(0.);
        cx.notify();
    });
    draw(&mut cx);
    let (minus, _) = stepper_bounds(&plugin, &mut cx);
    let win_h = cx.update(|window, _| window.viewport_size().height);
    assert!(
        win_h - minus.bottom() < px(24.),
        "stepper near bottom edge: minus={minus:?} win_h={win_h:?}"
    );
    for y in [
        minus.top() + px(1.),
        minus.center().y,
        minus.bottom() - px(1.),
    ] {
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        draw(&mut cx);
        cx.simulate_mouse_move(point(minus.center().x, y), None, Modifiers::none());
        cx.advance_clock(Duration::from_millis(700));
        draw(&mut cx);
        let tip = cx
            .debug_bounds("flea-tip Decrease Times")
            .unwrap_or_else(|| panic!("missing flipped stepper tip at y={y:?}"));
        assert!(tip.top() >= px(0.), "tip above top edge: {tip:?}");
        assert!(
            minus.top() - tip.bottom() >= px(1.) && minus.top() - tip.bottom() <= px(4.),
            "stepper tip must sit 2 px above target at y={y:?}: tip={tip:?} target={minus:?}"
        );
    }
}
