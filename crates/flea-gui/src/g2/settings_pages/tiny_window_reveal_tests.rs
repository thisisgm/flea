//! Regression tests for oversized Settings group headings in tiny 320x200 windows.
use super::{
    geometry::{self as g, GroupLayoutKind},
    panel::Side,
    places_group_interaction_tests::{add_font, open_settings, redraw},
    seams::Request,
    tests::english,
    view::SettingsView,
};
use crate::list::bench;
use flea::jsondoc::Json;
use flea::ui_logic_settings_pages::{rows::Row, Text};
use gpui::{px, size, Bounds, Entity, Pixels, VisualTestContext};

fn inside_clip(bounds: Bounds<Pixels>, clip: Bounds<Pixels>) -> bool {
    bounds.top() >= clip.top() - px(0.5) && bounds.bottom() <= clip.bottom() + px(0.5)
}

fn assert_action_band(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    check: impl FnOnce(Bounds<Pixels>, Bounds<Pixels>) -> bool,
    msg: &str,
) {
    let btn = cx
        .debug_bounds("settings-group-action")
        .expect("settings-group-action bounds");
    let clip = view.read_with(cx, |v, _| v.probe.bounds("pane-clip").expect("pane-clip"));
    assert!(check(btn, clip), "{msg}: btn={btn:?} clip={clip:?}");
}

fn selected_hit_id(view: &Entity<SettingsView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |v, _| {
        let (sec, idx) = v.panel.hit_target().expect("selected hit target");
        v.panel.everything_rows(sec)[idx].id.to_owned()
    })
}

fn assert_row_inside_clip(
    view: &Entity<SettingsView>,
    cx: &VisualTestContext,
    id: &str,
    msg: &str,
) {
    view.read_with(cx, |v, _| {
        let clip = v.probe.bounds("pane-clip").expect("pane-clip");
        let row = v
            .probe
            .bounds(&format!("row:{id}"))
            .unwrap_or_else(|| panic!("{msg}: missing row:{id}"));
        assert!(
            inside_clip(row, clip),
            "{msg}: row:{id} {row:?} not inside {clip:?} (results_scroll={} pane={:?})",
            v.panel.results_scroll,
            v.panel.pane
        );
    });
}

#[test]
fn tiny_320x200_oversized_stacked_group_action_reveals_plate_before_activating() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    let real_folder = std::env::temp_dir().to_string_lossy().into_owned();
    let (view, mut cx, emitted) = open_settings(&mut app, Json::Null, english(), (320., 200.), 20);
    view.update(&mut cx, |v, cx| {
        v.panel.facts.pane_path = real_folder;
        v.panel.rebuild();
        cx.notify();
    });
    redraw(&mut cx);

    let fav_idx = view.read_with(&cx, |v, _| {
        let idx = v
            .panel
            .rows
            .iter()
            .position(|row| row.action == "addFavourite")
            .expect("Favorites action group");
        assert_eq!(v.panel.side, Side::Pane);
        assert_eq!(v.panel.cursor, idx);
        assert_eq!(v.panel.group_layouts[idx], GroupLayoutKind::StackedAction);
        assert!(
            v.panel.heights()[idx] > v.panel.pane.1,
            "Favorites heading must exceed pane height at 320x200 text 20"
        );
        idx
    });

    for key in ["space", "enter"] {
        // 1. Scrolled to top (scroll == 0): heading fills clip while plate sits below clip.
        view.update(&mut cx, |v, cx| {
            v.panel.wheel(-2000.);
            cx.notify();
        });
        redraw(&mut cx);
        assert_eq!(view.read_with(&cx, |v, _| v.panel.scroll), 0.);
        assert_eq!(view.read_with(&cx, |v, _| v.panel.cursor), fav_idx);
        assert_action_band(
            &view,
            &mut cx,
            |btn, clip| btn.top() >= clip.bottom() - px(0.5),
            &format!("{key} from top: plate must sit below pane-clip"),
        );

        emitted.borrow_mut().clear();
        cx.simulate_keystrokes(key);
        assert!(
            emitted.borrow().is_empty(),
            "{key} from top: first press must not emit addFavourite"
        );
        redraw(&mut cx);
        assert_action_band(
            &view,
            &mut cx,
            inside_clip,
            &format!("{key} from top: first press must reveal plate inside pane-clip"),
        );

        cx.simulate_keystrokes(key);
        let adds = emitted
            .borrow()
            .iter()
            .filter(|req| **req == Request::Host("addFavourite".into()))
            .count();
        assert_eq!(
            adds, 1,
            "{key} from top: second press must emit addFavourite once"
        );

        // 2. Scrolled below the group: plate sits above clip; first key reveals plate, second activates.
        view.update(&mut cx, |v, cx| {
            v.panel.wheel(400.);
            cx.notify();
        });
        redraw(&mut cx);
        assert_action_band(
            &view,
            &mut cx,
            |btn, clip| btn.bottom() <= clip.top() + px(0.5),
            &format!("{key} from below: plate must sit above pane-clip"),
        );

        emitted.borrow_mut().clear();
        cx.simulate_keystrokes(key);
        assert!(
            emitted.borrow().is_empty(),
            "{key} from below: first press must not emit addFavourite"
        );
        redraw(&mut cx);
        assert_action_band(
            &view,
            &mut cx,
            inside_clip,
            &format!("{key} from below: first press must reveal plate inside pane-clip"),
        );

        cx.simulate_keystrokes(key);
        let adds = emitted
            .borrow()
            .iter()
            .filter(|req| **req == Request::Host("addFavourite".into()))
            .count();
        assert_eq!(
            adds, 1,
            "{key} from below: second press must emit addFavourite once"
        );
    }

    // Oversized StackedAction as the last focusable row still reveals its plate inside viewport.
    let s = g::Scale::at(&bench::bench_typeface().at_base(20));
    let mut group_row = Row::group("settings.places.favorites");
    group_row.action = "addFavourite";
    let footer = Row {
        footer: true,
        ..Row::hint(Text::data("Footer"))
    };
    let rows = [group_row, footer];
    let heights = [263., 60.];
    let groups = [GroupLayoutKind::StackedAction, GroupLayoutKind::Plain];
    let (band_top, band_bottom) =
        g::actionable_band(&rows[0], 0., heights[0], GroupLayoutKind::StackedAction, s);
    let scroll = g::reveal_with_groups(&rows, &heights, &groups, 0, 0., 128., s);
    assert!(
        band_top >= scroll && band_bottom <= scroll + 128.,
        "last-focusable oversized StackedAction plate [{band_top}..{band_bottom}] must sit inside [{scroll}..{}]",
        scroll + 128.
    );

    cx.update(|window, _| window.remove_window());
}

#[test]
fn tiny_320x200_search_reveals_selected_hit_under_oversized_heading() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    let (view, mut cx, _) = open_settings(&mut app, Json::Null, english(), (1280., 800.), 20);
    view.update(&mut cx, |v, cx| {
        v.panel.open_search();
        v.panel.query_changed("Built In".into());
        cx.notify();
    });
    redraw(&mut cx);
    assert_eq!(selected_hit_id(&view, &cx), "places.showHome");
    assert_row_inside_clip(&view, &cx, "places.showHome", "wide-initial");

    // Shrink to 320x200 where the "Built In" heading exceeds the 128 px pane.
    cx.simulate_resize(size(px(320.), px(200.)));
    redraw(&mut cx);
    assert_eq!(selected_hit_id(&view, &cx), "places.showHome");
    let heading_h = view.read_with(&cx, |v, _| {
        let title = v
            .probe
            .bounds("group-title:0")
            .expect("Built In search heading title");
        let section = v
            .probe
            .bounds("group-section:0")
            .expect("Built In search heading section");
        (f32::from(section.bottom() - title.top()), v.panel.pane.1)
    });
    assert!(
        heading_h.0 > heading_h.1,
        "Built In heading ({}) must exceed 320x200 pane ({})",
        heading_h.0,
        heading_h.1
    );
    assert_row_inside_clip(&view, &cx, "places.showHome", "320x200-after-resize");

    // Move down to Recent, then back up to Home: both must stay fully inside pane-clip.
    cx.simulate_keystrokes("down");
    redraw(&mut cx);
    assert_eq!(selected_hit_id(&view, &cx), "places.showRecent");
    assert_row_inside_clip(&view, &cx, "places.showRecent", "320x200-down-to-recent");

    cx.simulate_keystrokes("up");
    redraw(&mut cx);
    assert_eq!(selected_hit_id(&view, &cx), "places.showHome");
    assert_row_inside_clip(&view, &cx, "places.showHome", "320x200-up-back-to-home");

    // Move far enough down that Home leaves the clip, then walk back up to Home.
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("down");
    redraw(&mut cx);
    cx.simulate_keystrokes("up");
    cx.simulate_keystrokes("up");
    cx.simulate_keystrokes("up");
    redraw(&mut cx);
    assert_eq!(selected_hit_id(&view, &cx), "places.showHome");
    assert_row_inside_clip(
        &view,
        &cx,
        "places.showHome",
        "320x200-up-from-below-to-home",
    );

    // Manual wheel scroll on an unchanged 320x200 frame must be preserved.
    let before = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        before > 50.,
        "expected scrolled past Built In heading, got {before}"
    );
    view.update(&mut cx, |v, cx| {
        v.panel.wheel(-60.);
        cx.notify();
    });
    redraw(&mut cx);
    let after = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        (after - (before - 60.).max(0.)).abs() <= 0.5,
        "manual wheel scroll must stick on unchanged 320x200 frame: before={before} after={after}"
    );

    cx.update(|window, _| window.remove_window());
}

#[test]
fn tiny_320x200_fresh_and_replacement_search_reveals_first_hit_and_keeps_wheel() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    let (view, mut cx, _) = open_settings(&mut app, Json::Null, english(), (320., 200.), 20);
    view.update(&mut cx, |v, cx| {
        v.panel.open_search();
        v.panel.query_changed("Built In".into());
        cx.notify();
    });
    redraw(&mut cx);

    assert_eq!(selected_hit_id(&view, &cx), "places.showHome");
    let first_scroll = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        first_scroll > 0.,
        "fresh 320x200 search must scroll past oversized Built In heading, got {first_scroll}"
    );
    assert_row_inside_clip(&view, &cx, "places.showHome", "320x200-fresh-built-in");

    // Manual wheel turn on the unchanged 320x200 frame must stick.
    view.update(&mut cx, |v, cx| {
        v.panel.wheel(-60.);
        cx.notify();
    });
    redraw(&mut cx);
    let after_first_wheel = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        (after_first_wheel - (first_scroll - 60.).max(0.)).abs() <= 0.5,
        "manual wheel must stick after fresh search: before={first_scroll} after={after_first_wheel}"
    );

    // Replace with another query, then replace back to an oversized-heading query.
    view.update(&mut cx, |v, cx| {
        v.panel.query_changed("Appearance".into());
        cx.notify();
    });
    redraw(&mut cx);
    let mid_id = selected_hit_id(&view, &cx);
    assert_ne!(mid_id, "places.showHome");
    assert_row_inside_clip(&view, &cx, &mid_id, "320x200-replacement-appearance");

    view.update(&mut cx, |v, cx| {
        v.panel.query_changed("Built In".into());
        cx.notify();
    });
    redraw(&mut cx);

    assert_eq!(selected_hit_id(&view, &cx), "places.showHome");
    let replaced_scroll = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        replaced_scroll > 0.,
        "replacement 320x200 search must scroll past oversized Built In heading, got {replaced_scroll}"
    );
    assert_row_inside_clip(
        &view,
        &cx,
        "places.showHome",
        "320x200-replacement-built-in",
    );

    // Manual wheel turn after replacement query must also stick.
    view.update(&mut cx, |v, cx| {
        v.panel.wheel(-60.);
        cx.notify();
    });
    redraw(&mut cx);
    let after_second_wheel = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        (after_second_wheel - (replaced_scroll - 60.).max(0.)).abs() <= 0.5,
        "manual wheel must stick after replacement search: before={replaced_scroll} after={after_second_wheel}"
    );

    // Pre-measurement calls with empty heights or non-positive viewport defer first reveal until real geometry arrives.
    view.update(&mut cx, |v, _| {
        v.panel.query_changed("Built In".into());
        let saved_pane = v.panel.pane;
        v.panel.pane = (saved_pane.0, 0.);
        assert_eq!(v.panel.results_laid_out(&[205., 52.], Some((0, 1))), 0.);
        v.panel.pane = saved_pane;
        assert_eq!(v.panel.results_laid_out(&[], None), 0.);
        let revealed = v.panel.results_laid_out(&[205., 52.], Some((0, 1)));
        assert!(
            revealed > 0. && revealed <= 205. && 205. + 52. <= revealed + saved_pane.1 + 0.5,
            "deferred first layout must reveal hit once valid geometry arrives: revealed={revealed} pane={saved_pane:?}"
        );
    });

    cx.update(|window, _| window.remove_window());
}
