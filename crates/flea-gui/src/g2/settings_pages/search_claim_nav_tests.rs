//! Driven Settings relocation-reveal, wheel/menu cancel, and search Enter landing tests.
use super::nav_tests::{
    app_with_mono, assert_stop, assert_stop_in_frame, open_about_nav, open_about_nav_with_facts,
};
use super::*;
use crate::g2::settings_pages::{
    panel::{Panel, Side},
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use crate::list::bench;
use flea::jsondoc::{self, Json};
use flea::ui_logic_settings_pages::{about, rows::Kind};
use gpui::{
    point, px, size, Entity, KeyDownEvent, Keystroke, Modifiers, ScrollDelta, ScrollEvent,
    VisualTestContext,
};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx));
}

fn type_search_and_enter(cx: &mut VisualTestContext, query: &str) {
    cx.simulate_keystrokes("/");
    draw(cx);
    for ch in query.chars() {
        let key = if ch == ' ' {
            "space".into()
        } else {
            ch.to_lowercase().to_string()
        };
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke {
                key,
                key_char: Some(ch.to_string()),
                modifiers: Modifiers {
                    shift: ch.is_uppercase(),
                    ..Default::default()
                },
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        });
    }
    draw(cx);
    cx.simulate_keystrokes("enter");
}

fn focus_row(view: &Entity<SettingsView>, cx: &mut VisualTestContext, id: &str) {
    view.update(cx, |view, cx| {
        let idx = view.panel.rows.iter().position(|r| r.id == id).expect(id);
        view.panel.cursor = idx;
        view.panel.reveal();
        cx.notify();
    });
}

fn open_about_at_make_default(
    app: &mut gpui::TestAppContext,
) -> (Entity<SettingsView>, VisualTestContext, Claim) {
    let claim = Claim {
        probed: true,
        packaged: true,
        handler: DESKTOP.into(),
        trash_handler: DESKTOP.into(),
        ..Claim::default()
    };
    let facts = Facts {
        about: about::Facts {
            handler: DESKTOP.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let (view, mut cx) = open_about_nav_with_facts(app, claim.clone(), facts, 14, 1280., 400.);
    focus_row(&view, &mut cx, "updates.autoCheck");
    assert_stop(&view, &mut cx, "updates.autoCheck", "CheckBox", "start");
    cx.simulate_keystrokes("down");
    assert_stop(&view, &mut cx, "makeDefault", "CheckBox", "at pane foot");
    (view, cx, claim)
}

fn arm_rail_relocation(view: &Entity<SettingsView>, cx: &mut VisualTestContext, mut claim: Claim) {
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.panel.side), Side::Rail);
    let (before_lines, before_pane) =
        view.read_with(cx, |v, _| (v.panel.lines.clone(), v.panel.pane));
    claim.start();
    view.update(cx, |view, cx| {
        view.panel.make_default = claim.rows();
        view.panel.rebuild();
        cx.notify();
    });
    cx.update(|window, cx| {
        window.draw(cx);
        let v = view.read(cx);
        assert_eq!(v.panel.pane, before_pane, "pane size unchanged");
        assert_eq!(v.panel.lines, before_lines, "wrapped line vector unchanged");
        assert_eq!(v.panel.side, Side::Rail);
        assert_eq!(v.panel.rows[v.panel.cursor].id, "keyboardSheet");
    });
}

fn wheel_pane(view: &Entity<SettingsView>, cx: &mut VisualTestContext, delta: ScrollDelta) {
    let center = view
        .read_with(cx, |v, _| v.probe.bounds("pane-clip"))
        .expect("pane-clip")
        .center();
    cx.simulate_event(ScrollEvent {
        position: center,
        delta,
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    draw(cx);
}

#[test]
fn search_enter_on_disabled_about_checks_lands_on_enabled_stop_and_navigates() {
    let mut app = app_with_mono();
    let claim = Claim {
        probed: true,
        packaged: false,
        ..Claim::default()
    };
    let (view, mut cx) = open_about_nav(&mut app, claim, 20, 560., 720.);

    for (query, label) in [
        ("Make Flea the default", "unpackaged makeDefault"),
        (
            "Unlock encrypted drives in Flea",
            "unavailable unlockEncryptedDrives",
        ),
    ] {
        type_search_and_enter(&mut cx, query);
        view.read_with(&cx, |v, _| {
            assert_eq!(v.panel.query, None, "{label}: query must close on Enter");
            assert_eq!(v.panel.section, "about", "{label}: section must stay About");
            assert_eq!(v.panel.side, Side::Pane, "{label}: pane must own keys");
            assert!(v.panel.rows.iter().any(|r| r.id == "makeDefault"));
            assert!(v.panel.rows.iter().any(|r| r.id == "unlockEncryptedDrives"));
            assert!(v
                .panel
                .rows
                .iter()
                .any(|r| r.label == Text::Key("settings.default.uninstalled")));
        });
        assert_stop(&view, &mut cx, "keyboardSheet", "Button", label);
        cx.simulate_keystrokes("up");
        assert_stop(&view, &mut cx, "updates.autoCheck", "CheckBox", label);
        cx.simulate_keystrokes("down");
        assert_stop(&view, &mut cx, "keyboardSheet", "Button", label);
    }
    cx.update(|window, _| window.remove_window());
}

#[test]
fn search_enter_keeps_enabled_packaged_check_and_read_only_hint_targets() {
    let mut app = app_with_mono();
    let claim = Claim {
        probed: true,
        packaged: true,
        ..Claim::default()
    };
    let (view, mut cx) = open_about_nav(&mut app, claim, 20, 560., 720.);

    type_search_and_enter(&mut cx, "Make Flea the default");
    view.read_with(&cx, |v, _| {
        assert_eq!(v.panel.query, None);
        assert_eq!(v.panel.section, "about");
        assert_eq!(v.panel.side, Side::Pane);
    });
    assert_stop(&view, &mut cx, "makeDefault", "CheckBox", "enabled check");

    type_search_and_enter(&mut cx, "already");
    draw(&mut cx);
    view.read_with(&cx, |v, _| {
        assert_eq!(v.panel.query, None);
        assert_eq!(v.panel.section, "preview");
        assert_eq!(v.panel.side, Side::Pane);
        let row = &v.panel.rows[v.panel.cursor];
        assert_eq!(row.kind, Kind::Hint);
        assert_eq!(
            row.label.resolve(&v.panel.catalog),
            "Off still shows thumbnails that were already made."
        );
    });
    cx.update(|window, _| window.remove_window());
}

#[test]
fn packaged_about_relocation_reveals_replacement_without_line_change_and_preserves_wheel() {
    let mut app = app_with_mono();
    let (view, mut cx, mut claim) = open_about_at_make_default(&mut app);
    let (before_lines, before_pane) =
        view.read_with(&cx, |v, _| (v.panel.lines.clone(), v.panel.pane));
    claim.start();
    view.update(&mut cx, |view, cx| {
        view.panel.make_default = claim.rows();
        view.panel.rebuild();
        cx.notify();
    });
    cx.update(|window, cx| {
        window.draw(cx);
        let v = view.read(cx);
        assert_eq!(v.panel.pane, before_pane, "pane size unchanged");
        assert_eq!(v.panel.lines, before_lines, "wrapped line vector unchanged");
        assert_stop_in_frame(&view, window, cx, "keyboardSheet", "Button", "relocated");
    });

    let before_wheel = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(before_wheel > 20., "expected scrolled pane before wheel");
    wheel_pane(&view, &mut cx, ScrollDelta::Lines(point(0., 3.)));
    let saved_scroll = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(saved_scroll < before_wheel - 10.);
    view.update(&mut cx, |view, cx| {
        view.panel.rebuild();
        cx.notify();
    });
    draw(&mut cx);
    let after_rebuild = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!((after_rebuild - saved_scroll).abs() <= 0.5);
    assert_eq!(
        view.read_with(&cx, |v, _| v.panel.rows[v.panel.cursor].id.clone()),
        "keyboardSheet"
    );
    cx.update(|window, _| window.remove_window());
}

#[test]
fn rail_relocation_reveals_on_tab_return_while_clean_tab_preserves_wheel() {
    let mut app = app_with_mono();
    let (view, mut cx, claim) = open_about_at_make_default(&mut app);
    arm_rail_relocation(&view, &mut cx, claim);

    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| {
        window.draw(cx);
        assert_eq!(view.read(cx).panel.side, Side::Pane);
        assert_stop_in_frame(&view, window, cx, "keyboardSheet", "Button", "Tab return");
    });

    let before_wheel = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(before_wheel > 20., "expected scrolled pane before wheel");
    wheel_pane(&view, &mut cx, ScrollDelta::Lines(point(0., 3.)));
    let saved_scroll = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(saved_scroll < before_wheel - 10.);
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    assert_eq!(view.read_with(&cx, |v, _| v.panel.side), Side::Rail);
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    let (side, after_return) = view.read_with(&cx, |v, _| (v.panel.side, v.panel.scroll));
    assert_eq!(side, Side::Pane);
    assert!((after_return - saved_scroll).abs() <= 0.5);
    cx.update(|window, _| window.remove_window());
}

#[test]
fn horizontal_wheel_preserves_pending_reveal_while_vertical_wheel_cancels_it() {
    let mut app = app_with_mono();
    let (view, mut cx, claim) = open_about_at_make_default(&mut app);
    arm_rail_relocation(&view, &mut cx, claim);
    let before_h = view.read_with(&cx, |v, _| v.panel.scroll);
    wheel_pane(&view, &mut cx, ScrollDelta::Lines(point(3., 0.)));
    assert_eq!(view.read_with(&cx, |v, _| v.panel.scroll), before_h);
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| {
        window.draw(cx);
        assert_eq!(view.read(cx).panel.side, Side::Pane);
        assert_stop_in_frame(&view, window, cx, "keyboardSheet", "Button", "h-wheel");
    });
    cx.update(|window, _| window.remove_window());

    let (view, mut cx, claim) = open_about_at_make_default(&mut app);
    arm_rail_relocation(&view, &mut cx, claim);
    let before_v = view.read_with(&cx, |v, _| v.panel.scroll);
    wheel_pane(&view, &mut cx, ScrollDelta::Lines(point(0., 1.)));
    let after_v = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(after_v < before_v - 10., "vertical wheel moves scroll");
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    let (side, after_tab) = view.read_with(&cx, |v, _| (v.panel.side, v.panel.scroll));
    assert_eq!(side, Side::Pane);
    assert!((after_tab - after_v).abs() <= 0.5, "wheel cancels reveal");
    cx.update(|window, _| window.remove_window());
}

#[test]
fn choice_menu_click_and_escape_clears_stale_pending_reveal() {
    let mut app = app_with_mono();
    let mut panel = Panel::new(
        Box::new(MemoryStore::new(Json::Null)),
        Facts::default(),
        crate::row::fit_tests::catalog("en"),
    );
    panel.show_section("preview");
    panel.side = Side::Pane;
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(14);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(560.), px(260.)));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    focus_row(&view, &mut cx, "preview.externalThumbnails");
    draw(&mut cx);
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    let off = jsondoc::parse(r#"{"preview":{"thumbnails":"off"}}"#).unwrap();
    view.update(&mut cx, |view, cx| {
        view.panel.replace_store(Box::new(MemoryStore::new(off)));
        cx.notify();
    });
    draw(&mut cx);
    assert_eq!(view.read_with(&cx, |v, _| v.panel.side), Side::Rail);
    assert_eq!(
        view.read_with(&cx, |v, _| v.panel.rows[v.panel.cursor].id.clone()),
        "preview.quickLookExpanded"
    );
    view.update(&mut cx, |view, cx| {
        let clip = view.probe.bounds("pane-clip").expect("pane-clip");
        let row = view.probe.bounds("row:preview.thumbSize").expect("row");
        let shift = f32::from(row.top() - clip.top()) + 8.;
        view.panel.scroll = (view.panel.scroll + shift).max(0.);
        cx.notify();
    });
    draw(&mut cx);
    let click_at = view.read_with(&cx, |v, _| {
        let clip = v.probe.bounds("pane-clip").expect("pane-clip");
        let row = v.probe.bounds("row:preview.thumbSize").expect("row");
        assert!(row.top() < clip.top(), "thumbSize clipped above pane-clip");
        assert!(v.probe.row_has_pointer_room("preview.thumbSize"));
        row.intersect(&clip).center()
    });
    cx.simulate_click(click_at, Modifiers::none());
    draw(&mut cx);
    assert!(view.read_with(&cx, |v, _| v.choice_menu.opened()));
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    let saved_scroll = view.read_with(&cx, |v, _| {
        assert!(!v.choice_menu.opened());
        assert_eq!(v.panel.side, Side::Pane);
        assert_eq!(v.panel.rows[v.panel.cursor].id, "preview.thumbSize");
        v.panel.scroll
    });
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    let after = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!((after - saved_scroll).abs() <= 0.5, "menu clears reveal");
    cx.update(|window, _| window.remove_window());
}

#[test]
fn clamped_boundary_wheel_preserves_pending_reveal() {
    let mut app = app_with_mono();
    let (view, mut cx, claim) = open_about_at_make_default(&mut app);
    wheel_pane(&view, &mut cx, ScrollDelta::Lines(point(0., 10.)));
    assert_eq!(view.read_with(&cx, |v, _| v.panel.scroll), 0.);
    arm_rail_relocation(&view, &mut cx, claim);
    wheel_pane(&view, &mut cx, ScrollDelta::Lines(point(0., 1.)));
    assert_eq!(view.read_with(&cx, |v, _| v.panel.scroll), 0.);
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| {
        window.draw(cx);
        assert_eq!(view.read(cx).panel.side, Side::Pane);
        assert_stop_in_frame(&view, window, cx, "keyboardSheet", "Button", "clamped-top");
    });
    cx.update(|window, _| window.remove_window());

    let mut panel = Panel::new(
        Box::new(MemoryStore::new(Json::Null)),
        Facts::default(),
        crate::row::fit_tests::catalog("en"),
    );
    panel.pane = (400., 120.);
    panel.show_section("preview");
    let load_on = panel.rows.iter().position(|r| r.id == "preview.loadOn");
    panel.cursor = load_on.expect("preview.loadOn");
    panel.side = Side::Rail;
    panel.wheel(10_000.);
    let most = panel.scroll;
    let off = jsondoc::parse(r#"{"preview":{"column":false}}"#).expect("json");
    panel.replace_store(Box::new(MemoryStore::new(off)));
    panel.wheel(96.);
    assert_eq!(panel.scroll, most);
    panel.key("tab", "", false);
    assert!(most > 20. && panel.scroll < most - 10., "clamped-bottom");
}
