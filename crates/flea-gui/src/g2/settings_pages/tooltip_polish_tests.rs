//! Tooltip freshness, edge placement, bounded anchor retention, localized clear, and 24x24 targets.
use super::scroll_tests::draw;
use super::sheet::{Sheet, Sources};
use super::tests::{english, panel};
use super::{Request, SettingsView, SheetView};
use flea::i18n::{I18n, Paths};
use flea::jsondoc::{self, Json};
use gpui::{
    point, px, size, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext,
};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

fn catalog(code: &str, direction: &str) -> Arc<I18n> {
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("flea-tip-pol-{}-{run}", std::process::id()));
    std::fs::create_dir(&root).expect("fresh temp dir");
    let registry = root.join("omarchy/default/i18n");
    std::fs::create_dir_all(&registry).unwrap();
    std::fs::write(
        registry.join("locales.json"),
        format!(r#"{{"{code}":{{"name":"{code}","direction":"{direction}"}}}}"#),
    )
    .unwrap();
    std::fs::write(root.join("language"), format!("{code}\n")).unwrap();
    let catalogs = root.join("catalogs");
    std::fs::create_dir_all(catalogs.join(code)).unwrap();
    std::fs::write(
        catalogs.join(code).join("flea.json"),
        r#"{"card.close":"Fermer","search.clear":"Effacer la recherche"}"#,
    )
    .unwrap();
    let i18n = I18n::load(Paths {
        omarchy: root.join("omarchy"),
        language_file: root.join("language"),
        catalogs: vec![catalogs],
    });
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(i18n.language(), code);
    Arc::new(i18n)
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    draw(cx);
}

fn a11y_has_button(cx: &mut VisualTestContext, label: &str) -> bool {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        nodes.iter().any(|(_, node)| {
            node.get("aria").is_some_and(|aria| {
                aria.get("role").and_then(Json::as_str) == Some("Button")
                    && aria.get("label").and_then(Json::as_str) == Some(label)
            })
        })
    })
}

#[gpui::test]
fn hovered_close_tooltip_tracks_resize_and_locale_swap(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.activate_window();
        view
    });
    cx.simulate_resize(size(px(1100.), px(1600.)));
    draw(&mut cx);
    let before = view.read_with(&cx, |view, _| view.probe.bounds("close").unwrap());
    cx.simulate_mouse_move(before.center(), None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(700));
    draw(&mut cx);
    let tip = cx
        .debug_bounds("flea-tip Close")
        .expect("initial Close tip");
    assert!(
        tip.top() >= before.bottom() + px(1.) && tip.top() <= before.bottom() + px(4.),
        "initial gap: {tip:?} vs {before:?}"
    );

    // Raise window height by 16 px without moving the pointer: the centered card moves down 8 px.
    cx.simulate_resize(size(px(1100.), px(1616.)));
    draw(&mut cx);
    let after = view.read_with(&cx, |view, _| view.probe.bounds("close").unwrap());
    assert!(after.top() > before.top() + px(4.), "card moved down");
    if let Some(tip) = cx.debug_bounds("flea-tip Close") {
        assert!(
            tip.top() >= after.bottom() + px(1.) && tip.top() <= after.bottom() + px(4.),
            "resized tip must not overlap close control: {tip:?} vs {after:?}"
        );
    }

    // Live locale swap en -> fr must retire stale English "Close" in favor of "Fermer".
    view.update(&mut cx, |view, cx| {
        view.panel.set_catalog(catalog("fr", "ltr"));
        cx.notify();
    });
    draw(&mut cx);
    assert!(
        cx.debug_bounds("flea-tip Close").is_none(),
        "stale English Close tooltip outlived French catalog swap"
    );
    let after_fr = view.read_with(&cx, |view, _| view.probe.bounds("close").unwrap());
    let fr_tip = cx
        .debug_bounds("flea-tip Fermer")
        .expect("updated French Fermer tooltip");
    assert!(
        fr_tip.top() >= after_fr.bottom() + px(1.) && fr_tip.top() <= after_fr.bottom() + px(4.),
        "French tip gap: {fr_tip:?} vs {after_fr:?}"
    );
}

#[gpui::test]
fn bottom_edge_tooltip_flips_cleanly_above_control_without_overlap(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let mut p = panel(r#"{"tagNames":{"red":"Urgent"}}"#);
        p.show_section("places");
        let view = SettingsView::new(p, cx);
        window.activate_window();
        view
    });
    cx.simulate_resize(size(px(900.), px(340.)));
    view.update(&mut cx, |view, cx| {
        let red = view
            .panel
            .rows
            .iter()
            .position(|row| row.id == "tagNames.red")
            .unwrap();
        view.panel.cursor = red;
        view.panel.reveal();
        cx.notify();
    });
    draw(&mut cx);
    // Scroll so tagNames.red:reset sits fully visible at the bottom of pane-clip (within 19 px of viewport bottom).
    let (reset, clip) = view.read_with(&cx, |view, _| {
        (
            view.probe.bounds("tagNames.red:reset").unwrap(),
            view.probe.bounds("pane-clip").unwrap(),
        )
    });
    let target_bottom = clip.bottom() - px(1.);
    let shift = f32::from(reset.bottom() - target_bottom);
    view.update(&mut cx, |view, cx| {
        view.panel.scroll = (view.panel.scroll + shift).max(0.);
        cx.notify();
    });
    draw(&mut cx);
    let reset = view.read_with(&cx, |view, _| {
        view.probe.bounds("tagNames.red:reset").unwrap()
    });
    assert!(
        px(340.) - reset.bottom() < px(24.),
        "control near bottom edge: {reset:?}"
    );
    for y in [
        reset.top() + px(1.),
        reset.center().y,
        reset.bottom() - px(1.),
    ] {
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        draw(&mut cx);
        cx.simulate_mouse_move(point(reset.center().x, y), None, Modifiers::none());
        cx.advance_clock(Duration::from_millis(700));
        draw(&mut cx);
        let tip = cx
            .debug_bounds("flea-tip Reset name")
            .unwrap_or_else(|| panic!("flipped tip missing at y={y:?}"));
        assert!(tip.top() >= px(0.), "tip stays inside top edge: {tip:?}");
        assert!(
            reset.top() - tip.bottom() >= px(1.) && reset.top() - tip.bottom() <= px(4.),
            "flipped tip must clear top edge by 2 px without overlapping target at y={y:?}: tip={tip:?} target={reset:?}"
        );
    }
}

#[gpui::test]
fn thousand_favorites_retain_zero_leaked_or_offscreen_anchors(cx: &mut TestAppContext) {
    let make = |n: usize| {
        let items: Vec<String> = (0..n)
            .map(|i| format!(r#"{{"label":"Fav{i}","path":"/fav/{i}"}}"#))
            .collect();
        format!(r#"{{"places":{{"favourites":[{}]}}}}"#, items.join(","))
    };
    let open_places = |cx: &mut TestAppContext, json: String| {
        let (view, mut vcx) = cx.add_window_view(move |window, cx| {
            let mut p = panel(&json);
            p.show_section("places");
            let view = SettingsView::new(p, cx);
            window.activate_window();
            view
        });
        let win = vcx.update(|window, _| window.window_handle().window_id());
        vcx.simulate_resize(size(px(1100.), px(700.)));
        draw(&mut vcx);
        (view, vcx, win)
    };
    let (view, mut cx_a, win_a) = open_places(cx, make(1000));
    let with_many = cx.update(|cx| crate::controls::live_anchor_count(win_a, cx));
    assert!(with_many > 6 && with_many < 100, "mounted={with_many}");
    // Keep a peer Places window open with >= 7 anchors to prove per-window isolation.
    let (_peer, mut cx_b, win_b) = open_places(cx, make(12));
    assert!(cx.update(|cx| crate::controls::live_anchor_count(win_b, cx)) >= 7);
    view.update(&mut cx_a, |view, cx| {
        let mut single = panel(&make(1));
        single.show_section("places");
        view.panel = single;
        cx.notify();
    });
    draw(&mut cx_a);
    draw(&mut cx_a);
    let with_one = cx.update(|cx| crate::controls::live_anchor_count(win_a, cx));
    assert!(
        with_one <= 6 && with_one < with_many,
        "with_one={with_one} with_many={with_many}"
    );
    cx_a.update(|window, _| window.remove_window());
    cx_a.run_until_parked();
    assert_eq!(
        cx.update(|cx| crate::controls::live_anchor_count(win_a, cx)),
        0
    );
    assert!(cx.update(|cx| crate::controls::live_anchor_count(win_b, cx)) >= 7);
    cx_b.update(|window, _| window.remove_window());
    cx_b.run_until_parked();
    assert_eq!(
        cx.update(|cx| crate::controls::live_anchor_count(win_b, cx)),
        0
    );
}

#[gpui::test]
fn search_clear_buttons_use_localized_clear_search_label(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.activate_window();
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(1100.), px(700.)));
    cx.simulate_keystrokes("/ v");
    draw(&mut cx);
    let clear = view.read_with(&cx, |view, _| view.probe.bounds("search-clear").unwrap());
    assert!(a11y_has_button(&mut cx, "Clear search"));
    cx.simulate_mouse_move(clear.center(), None, Modifiers::none());
    cx.advance_clock(Duration::from_millis(700));
    draw(&mut cx);
    assert!(cx.debug_bounds("flea-tip Clear search").is_some());
    assert!(cx.debug_bounds("flea-tip Dismiss").is_none());

    view.update(&mut cx, |view, cx| {
        view.panel.set_catalog(catalog("fr", "ltr"));
        cx.notify();
    });
    draw(&mut cx);
    assert!(a11y_has_button(&mut cx, "Effacer la recherche"));
    assert!(cx.debug_bounds("flea-tip Effacer la recherche").is_some());

    // Shortcuts sheet search clear button shares the same localized label.
    let (_sheet, mut scx) = cx.add_window_view(|window, cx| {
        let mut sheet = Sheet::new("default", english(), Sources::default());
        sheet.query_changed("view".into());
        let view = SheetView::new(sheet, cx);
        window.activate_window();
        window.focus(&view.focus, cx);
        view
    });
    scx.simulate_accessibility_activation();
    scx.simulate_resize(size(px(1100.), px(700.)));
    draw(&mut scx);
    let clear = scx.debug_bounds("sheet-query-clear").expect("sheet clear");
    assert!(a11y_has_button(&mut scx, "Clear search"));
    scx.simulate_mouse_move(clear.center(), None, Modifiers::none());
    scx.advance_clock(Duration::from_millis(700));
    draw(&mut scx);
    assert!(scx.debug_bounds("flea-tip Clear search").is_some());
}

#[gpui::test]
fn favorite_remove_and_tag_reset_meet_24x24_hit_floor_on_outer_edges(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let mut p = panel(
            r#"{"places":{"favourites":[{"label":"P","path":"/p"},{"label":"Q","path":"/q"}]},"tagNames":{"red":"Urgent"}}"#,
        );
        p.show_section("places");
        let view = SettingsView::new(p, cx);
        window.activate_window();
        view
    });
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = requests.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, request: &Request, _| {
            seen.borrow_mut().push(request.clone())
        })
        .detach();
    });
    cx.simulate_resize(size(px(1100.), px(760.)));
    draw(&mut cx);
    let (drag0, rem0, rem1) = view.read_with(&cx, |view, _| {
        let id0 = view
            .panel
            .rows
            .iter()
            .find(|r| r.favourite == Some(0))
            .unwrap()
            .id
            .clone();
        let id1 = view
            .panel
            .rows
            .iter()
            .find(|r| r.favourite == Some(1))
            .unwrap()
            .id
            .clone();
        (
            view.probe.bounds(&format!("{id0}:drag")).unwrap(),
            view.probe.bounds(&format!("{id0}:remove")).unwrap(),
            view.probe.bounds(&format!("{id1}:remove")).unwrap(),
        )
    });
    assert!(
        rem0.size.width >= px(24.) && rem0.size.height >= px(24.),
        "{rem0:?}"
    );
    assert!(
        drag0.size.width >= px(24.) && drag0.right() <= rem0.left(),
        "drag={drag0:?} rem={rem0:?}"
    );
    // Verify outer 3 px on left and right edges accept clicks.
    click(&mut cx, point(rem0.left() + px(1.5), rem0.center().y));
    click(&mut cx, point(rem1.right() - px(1.5), rem1.center().y));
    assert_eq!(
        *requests.borrow(),
        [Request::RemoveFavourite(0), Request::RemoveFavourite(1)]
    );

    view.update(&mut cx, |view, cx| {
        view.panel.cursor = view.panel.rows.len().saturating_sub(1);
        view.panel.reveal();
        cx.notify();
    });
    draw(&mut cx);
    let reset = view.read_with(&cx, |view, _| {
        view.probe.bounds("tagNames.red:reset").unwrap()
    });
    assert!(
        reset.size.width >= px(24.) && reset.size.height >= px(24.),
        "{reset:?}"
    );
    click(&mut cx, point(reset.left() + px(1.5), reset.center().y));
    let tag_red = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("red"))
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_owned()
        })
    };
    assert_eq!(tag_red(&cx), "");
    view.update(&mut cx, |view, cx| {
        let mut p = panel(r#"{"tagNames":{"red":"Urgent"}}"#);
        p.show_section("places");
        p.cursor = p.rows.len().saturating_sub(1);
        p.reveal();
        view.panel = p;
        cx.notify();
    });
    draw(&mut cx);
    let reset = view.read_with(&cx, |view, _| {
        view.probe.bounds("tagNames.red:reset").unwrap()
    });
    click(&mut cx, point(reset.right() - px(1.5), reset.center().y));
    assert_eq!(tag_red(&cx), "");
}
