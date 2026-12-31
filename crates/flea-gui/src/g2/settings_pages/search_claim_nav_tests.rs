//! Driven Settings relocation-reveal and search Enter landing tests for disabled About checkboxes.
use super::nav_tests::{
    app_with_mono, assert_stop, assert_stop_in_frame, open_about_nav, open_about_nav_with_facts,
};
use super::*;
use crate::g2::settings_pages::{panel::Side, seams::Facts};
use flea::ui_logic_settings_pages::{about, rows::Kind};
use gpui::{
    point, KeyDownEvent, Keystroke, Modifiers, ScrollDelta, ScrollEvent, VisualTestContext,
};

fn type_search_and_enter(cx: &mut VisualTestContext, query: &str) {
    cx.simulate_keystrokes("/");
    cx.update(|window, cx| window.draw(cx));
    for ch in query.chars() {
        let key = if ch == ' ' {
            "space".to_string()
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
    cx.update(|window, cx| window.draw(cx));
    cx.simulate_keystrokes("enter");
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
        assert_stop(
            &view,
            &mut cx,
            "keyboardSheet",
            "Button",
            &format!("{label}: Enter lands on enabled stop"),
        );

        cx.simulate_keystrokes("up");
        assert_stop(
            &view,
            &mut cx,
            "updates.autoCheck",
            "CheckBox",
            &format!("{label}: Up after Enter navigates cleanly"),
        );

        cx.simulate_keystrokes("down");
        assert_stop(
            &view,
            &mut cx,
            "keyboardSheet",
            "Button",
            &format!("{label}: Down after Enter navigates cleanly"),
        );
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
    assert_stop(
        &view,
        &mut cx,
        "makeDefault",
        "CheckBox",
        "packaged enabled makeDefault lands directly on makeDefault",
    );

    type_search_and_enter(&mut cx, "already");
    cx.update(|window, cx| window.draw(cx));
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
    let claim = Claim {
        probed: true,
        packaged: true,
        handler: DESKTOP.into(),
        ..Claim::default()
    };
    let facts = Facts {
        about: about::Facts {
            handler: DESKTOP.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let (view, mut cx) = open_about_nav_with_facts(&mut app, claim.clone(), facts, 14, 1280., 400.);

    // Navigate from autoCheck down to makeDefault at the foot of the 1280x400 pane.
    view.update(&mut cx, |view, cx| {
        let idx = view
            .panel
            .rows
            .iter()
            .position(|r| r.id == "updates.autoCheck")
            .expect("autoCheck row");
        view.panel.cursor = idx;
        view.panel.reveal();
        cx.notify();
    });
    assert_stop(&view, &mut cx, "updates.autoCheck", "CheckBox", "start");
    cx.simulate_keystrokes("down");
    assert_stop(&view, &mut cx, "makeDefault", "CheckBox", "at pane foot");

    let (before_lines, before_pane) =
        view.read_with(&cx, |v, _| (v.panel.lines.clone(), v.panel.pane));
    // Claim::start() replaces the one-line default-on note with the one-line releasing note.
    let mut running = claim;
    running.start();
    view.update(&mut cx, |view, cx| {
        view.panel.make_default = running.rows();
        view.panel.rebuild();
        cx.notify();
    });
    // First draw with NO test-side reveal(): line counts stay unchanged, replacement is visible.
    cx.update(|window, cx| {
        window.draw(cx);
        let v = view.read(cx);
        assert_eq!(v.panel.pane, before_pane, "pane size unchanged");
        assert_eq!(v.panel.lines, before_lines, "wrapped line vector unchanged");
        assert_stop_in_frame(
            &view,
            window,
            cx,
            "keyboardSheet",
            "Button",
            "first draw after inert relocation",
        );
    });

    // Positive control: wheeling away and triggering an unrelated rebuild preserves scroll.
    let center = view
        .read_with(&cx, |v, _| v.probe.bounds("pane-clip"))
        .expect("pane-clip")
        .center();
    let before_wheel = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(before_wheel > 20., "expected scrolled pane before wheel");
    cx.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Lines(point(0., 3.)),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    cx.update(|window, cx| window.draw(cx));
    let saved_scroll = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(
        saved_scroll < before_wheel - 10.,
        "wheel must move scroll ({saved_scroll} vs {before_wheel})"
    );
    view.update(&mut cx, |view, cx| {
        view.panel.rebuild();
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx));
    let after_rebuild = view.read_with(&cx, |v, _| v.panel.scroll);
    assert!(
        (after_rebuild - saved_scroll).abs() <= 0.5,
        "unrelated rebuild must preserve wheel scroll ({after_rebuild} vs {saved_scroll})"
    );
    assert_eq!(
        view.read_with(&cx, |v, _| v.panel.rows[v.panel.cursor].id.clone()),
        "keyboardSheet",
        "unrelated rebuild keeps enabled cursor"
    );

    cx.update(|window, _| window.remove_window());
}
