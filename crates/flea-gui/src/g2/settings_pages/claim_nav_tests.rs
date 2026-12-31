//! Driven Settings About keyboard traversal: skip inert Check rows, keep one visible focus cue and active descendant.
use super::*;
use crate::g2::settings_pages::{
    panel::{Panel, Side},
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use crate::list::bench;
use flea::jsondoc::{self, Json};
use flea::ui_logic_settings_pages::{
    about,
    rows::{focusable, Kind},
    update,
};
use gpui::{px, size, Entity, VisualTestContext};

pub(super) fn app_with_mono() -> gpui::TestAppContext {
    let app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
        cx.set_global(crate::palette::Theme::default());
    });
    app
}

pub(super) fn open_about_nav_with_facts(
    app: &mut gpui::TestAppContext,
    claim: Claim,
    facts: Facts,
    base: u32,
    w: f32,
    h: f32,
) -> (Entity<SettingsView>, VisualTestContext) {
    let mut panel = Panel::new(
        Box::new(MemoryStore::new(Json::Null)),
        facts,
        crate::row::fit_tests::catalog("en"),
    );
    panel.make_default = claim.rows();
    panel.show_section("about");
    panel.side = Side::Pane;
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(base);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(w), px(h)));
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    (view, cx)
}

pub(super) fn open_about_nav(
    app: &mut gpui::TestAppContext,
    claim: Claim,
    base: u32,
    w: f32,
    h: f32,
) -> (Entity<SettingsView>, VisualTestContext) {
    open_about_nav_with_facts(app, claim, Facts::default(), base, w, h)
}

pub(super) fn assert_stop_in_frame(
    view: &Entity<SettingsView>,
    window: &mut gpui::Window,
    cx: &gpui::App,
    expected_id: &str,
    expected_role: &str,
    step: &str,
) {
    let v = view.read(cx);
    let row = &v.panel.rows[v.panel.cursor];
    assert_eq!(
        row.id, expected_id,
        "{step}: cursor landed on {:?}, expected {expected_id:?}",
        row.id
    );
    assert!(
        focusable(row),
        "{step}: focused row {expected_id:?} must be focusable"
    );
    let expected_cue = format!("focus-cue:{expected_id}");
    let cues = v.probe.keys_with_prefix("focus-cue:");
    assert_eq!(
        cues,
        vec![expected_cue.clone()],
        "{step}: expected exactly one visible row focus cue for {expected_id}, got {cues:?}"
    );
    let cue_bounds = v
        .probe
        .bounds(&expected_cue)
        .expect("visible focus cue bounds");
    let row_bounds = v
        .probe
        .bounds(&format!("row:{expected_id}"))
        .expect("focused row bounds");
    assert_eq!(
        cue_bounds, row_bounds,
        "{step}: focus cue bounds must cover the focused row"
    );
    let clip = v.probe.bounds("pane-clip").expect("pane-clip bounds");
    let visible = cue_bounds.intersect(&clip);
    assert!(
        visible.size.height >= row_bounds.size.height - px(0.5)
            && cue_bounds.top() >= clip.top() - px(0.5),
        "{step}: focus cue {cue_bounds:?} must intersect pane-clip {clip:?} at full row height"
    );
    let fade = Panel::fade_height(
        &v.panel.rows,
        &v.panel.heights(),
        v.panel.scroll,
        v.panel.pane.1,
        v.panel.scale,
    );
    assert!(
        cue_bounds.bottom() <= clip.bottom() - px(fade) + px(0.5),
        "{step}: focus cue {cue_bounds:?} clipped under fade {fade} in {clip:?}"
    );

    let tree = jsondoc::parse(&window.debug_a11y_tree_json().expect("a11y tree")).unwrap();
    let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
    let active_id = tree
        .get("active_descendant_focus")
        .and_then(Json::as_str)
        .unwrap_or_else(|| panic!("{step}: missing active_descendant_focus on {expected_id}"));
    let active = nodes
        .iter()
        .find_map(|(id, node)| (id == active_id).then_some(node))
        .unwrap_or_else(|| panic!("{step}: active descendant {active_id} missing from nodes"));
    let aria = active.get("aria").expect("aria payload");
    assert_eq!(
        aria.get("role").and_then(Json::as_str),
        Some(expected_role),
        "{step}: active descendant role on {expected_id}"
    );
    let expected_label = row.label.resolve(&v.panel.catalog);
    assert_eq!(
        aria.get("label").and_then(Json::as_str),
        Some(expected_label.as_str()),
        "{step}: active descendant label on {expected_id}"
    );
    let actions = aria
        .get("on_action")
        .and_then(Json::as_array)
        .unwrap_or_default();
    assert!(
        actions.iter().any(|a| a.as_str() == Some("Click")),
        "{step}: active descendant on {expected_id} must be enabled/clickable"
    );
}

pub(super) fn assert_stop(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    expected_id: &str,
    expected_role: &str,
    step: &str,
) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        assert_stop_in_frame(view, window, cx, expected_id, expected_role, step);
    });
}

#[test]
fn unpackaged_about_keyboard_skips_inert_checks_with_one_focus_cue_and_active_descendant() {
    let mut app = app_with_mono();
    let claim = Claim {
        probed: true,
        packaged: false,
        ..Claim::default()
    };
    let (view, mut cx) = open_about_nav(&mut app, claim, 20, 560., 720.);

    // Start from autoCheck and traverse Down through the next enabled stop and back Up.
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
    assert_stop(
        &view,
        &mut cx,
        "updates.autoCheck",
        "CheckBox",
        "initial autoCheck",
    );

    // Disabled rows and the unpackaged installation note remain visible even though keyboard skips them.
    view.read_with(&cx, |v, _| {
        assert!(v.probe.bounds("row:makeDefault").is_some());
        assert!(v.probe.bounds("row:unlockEncryptedDrives").is_some());
        assert!(v
            .panel
            .rows
            .iter()
            .any(|r| r.label == Text::Key("settings.default.uninstalled")));
    });

    cx.simulate_keystrokes("down");
    assert_stop(
        &view,
        &mut cx,
        "keyboardSheet",
        "Button",
        "down skips inert makeDefault and unavailable drive switch",
    );

    cx.simulate_keystrokes("up");
    assert_stop(
        &view,
        &mut cx,
        "updates.autoCheck",
        "CheckBox",
        "up skips inert checks back to autoCheck",
    );

    cx.simulate_keystrokes("end");
    assert_stop(&view, &mut cx, "support", "Button", "end lands on support");

    cx.simulate_keystrokes("home");
    assert_stop(
        &view,
        &mut cx,
        "language",
        "Button",
        "home lands on language",
    );

    cx.update(|window, _| window.remove_window());
}

#[test]
fn packaged_about_visits_enabled_make_default_skips_unavailable_drive_and_reconciles_on_disable() {
    let mut app = app_with_mono();
    let packaged_claim = Claim {
        probed: true,
        packaged: true,
        ..Claim::default()
    };
    let (view, mut cx) = open_about_nav(&mut app, packaged_claim.clone(), 20, 560., 720.);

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
    assert_stop(
        &view,
        &mut cx,
        "updates.autoCheck",
        "CheckBox",
        "packaged start on autoCheck",
    );

    cx.simulate_keystrokes("down");
    assert_stop(
        &view,
        &mut cx,
        "makeDefault",
        "CheckBox",
        "packaged down stops on enabled makeDefault",
    );

    cx.simulate_keystrokes("down");
    assert_stop(
        &view,
        &mut cx,
        "keyboardSheet",
        "Button",
        "packaged down skips unavailable drive switch",
    );

    cx.simulate_keystrokes("up");
    assert_stop(
        &view,
        &mut cx,
        "makeDefault",
        "CheckBox",
        "packaged up returns to enabled makeDefault",
    );

    // Simulate a backend reply disabling makeDefault while focused: cursor reconciles cleanly.
    let mut running_claim = packaged_claim;
    running_claim.start();
    view.update(&mut cx, |view, cx| {
        view.panel.make_default = running_claim.rows();
        view.panel.rebuild();
        view.panel.reveal();
        cx.notify();
    });
    assert_stop(
        &view,
        &mut cx,
        "keyboardSheet",
        "Button",
        "reply disabling makeDefault reconciles cursor to next enabled stop",
    );

    // Separate running-update Action contract stays intact: inert Action remains a focus stop.
    let checking_rows = about::rows(
        &flea::ui_logic_settings_pages::about::Facts {
            update: update::checking(&update::idle()),
            ..Default::default()
        },
        true,
        "English",
        Vec::new(),
    );
    let update_row = checking_rows
        .iter()
        .find(|r| r.id == "updateFlea")
        .expect("updateFlea row");
    assert_eq!(update_row.kind, Kind::Action);
    assert!(update_row.inert);
    assert!(focusable(update_row));

    cx.update(|window, _| window.remove_window());
}
