//! Mouse click-to-edit, click-reset, search hit activation, and editor sync for Settings > Places > Tag Names (#340).
use super::ime_tests::draw;
use super::tests::panel;
use super::view::SettingsView;
use flea::jsondoc::Json;
use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext};

fn click(cx: &mut gpui::VisualTestContext, at: Point<Pixels>) {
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

#[gpui::test]
fn clicking_tag_name_row_edits_keeps_draft_on_reclick_and_reset_clears(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(panel("{}"), cx));
    view.update(&mut cx, |view, cx| {
        view.panel.show_section("places");
        let red_row = view
            .panel
            .rows
            .iter()
            .position(|row| row.id == "tagNames.red")
            .expect("red tag row");
        view.panel.cursor = red_row;
        view.panel.reveal();
        cx.notify();
    });
    draw(&mut cx);

    let red_row_box = view.read_with(&cx, |view, _| {
        view.probe
            .bounds("row:tagNames.red")
            .expect("tagNames.red row painted")
    });
    // Click on the left label area of the row to start editing.
    click(
        &mut cx,
        gpui::point(red_row_box.left() + gpui::px(40.), red_row_box.center().y),
    );
    view.read_with(&cx, |view, _| {
        assert!(
            view.panel.editing_tag(),
            "mouse click must open inline tag editor"
        );
        assert_eq!(view.panel.tag_draft(), Some(""));
    });

    cx.simulate_keystrokes("U r g e n t");
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.tag_draft(), Some("Urgent"));
    });

    // Clicking the same row's label while already editing must not wipe the unsaved draft.
    click(
        &mut cx,
        gpui::point(red_row_box.left() + gpui::px(40.), red_row_box.center().y),
    );
    view.read_with(&cx, |view, _| {
        assert!(view.panel.editing_tag());
        assert_eq!(view.panel.tag_draft(), Some("Urgent"));
    });

    // Commit with Enter and verify the reset button clears back to default.
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert!(!view.panel.editing_tag());
        assert_eq!(
            view.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("red"))
                .and_then(Json::as_str),
            Some("Urgent")
        );
    });

    let reset_box = view.read_with(&cx, |view, _| {
        view.probe
            .bounds("tagNames.red:reset")
            .expect("reset button painted for customized tag")
    });
    click(&mut cx, reset_box.center());
    view.read_with(&cx, |view, _| {
        assert_eq!(
            view.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("red"))
                .and_then(Json::as_str)
                .unwrap_or(""),
            ""
        );
    });
}

#[gpui::test]
fn switching_between_empty_tag_rows_resets_editor_and_section_switch_commits(
    cx: &mut TestAppContext,
) {
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(panel("{}"), cx));
    view.update(&mut cx, |view, cx| {
        view.panel.show_section("places");
        let orange_row = view
            .panel
            .rows
            .iter()
            .position(|row| row.id == "tagNames.orange")
            .expect("orange tag row");
        view.panel.cursor = orange_row;
        view.panel.reveal();
        cx.notify();
    });
    draw(&mut cx);

    let (orange_box, yellow_box) = view.read_with(&cx, |view, _| {
        (
            view.probe
                .bounds("row:tagNames.orange")
                .expect("orange painted"),
            view.probe
                .bounds("row:tagNames.yellow")
                .expect("yellow painted"),
        )
    });
    click(
        &mut cx,
        gpui::point(orange_box.left() + gpui::px(40.), orange_box.center().y),
    );
    view.update(&mut cx, |view, _| {
        // Seed a registered line marker to confirm switching to another empty TagName row resets it.
        view.editor.drawn.borrow_mut().line.registered = Some(u64::MAX);
    });
    click(
        &mut cx,
        gpui::point(yellow_box.left() + gpui::px(40.), yellow_box.center().y),
    );
    view.read_with(&cx, |view, _| {
        assert_eq!(
            view.panel.tag_edit.as_ref().map(|e| e.slot),
            Some("yellow")
        );
        assert_ne!(
            view.editor.drawn.borrow().line.registered,
            Some(u64::MAX),
            "sync_editor must reset drawn line registration when switching between rows with equal text"
        );
    });

    // Typing a draft and switching section commits instead of discarding.
    cx.simulate_keystrokes("F o c u s");
    draw(&mut cx);
    view.update(&mut cx, |view, cx| {
        view.panel.show_section("view");
        cx.notify();
    });
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert!(!view.panel.editing_tag());
        assert_eq!(
            view.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("yellow"))
                .and_then(Json::as_str),
            Some("Focus")
        );
    });

    // Clicking a TagName hit in Settings search jumps to Places and starts editing it.
    view.update(&mut cx, |view, cx| {
        view.panel.open_search();
        view.panel.query_changed("Focus".into());
        view.panel.press_hit(0, super::Press::Row);
        cx.notify();
    });
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.section, "places");
        assert_eq!(view.panel.tag_edit.as_ref().map(|e| e.slot), Some("yellow"));
    });
}

fn open_places_tail(
    cx: &mut TestAppContext,
    json: &str,
    corner: f32,
) -> (gpui::Entity<SettingsView>, gpui::VisualTestContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| {
        let mut p = panel(json);
        p.facts.corner = corner;
        SettingsView::new(p, cx)
    });
    view.update(&mut cx, |view, cx| {
        view.panel.show_section("places");
        view.panel.cursor = view.panel.rows.len().saturating_sub(1);
        view.panel.reveal();
        cx.notify();
    });
    draw(&mut cx);
    (view, cx)
}

#[gpui::test]
fn tag_marks_stay_circular_at_zero_corner_and_align_values_and_editor(cx: &mut TestAppContext) {
    use flea::ui_logic_rail_places::tags;

    let (view, mut cx) = open_places_tail(
        cx,
        r#"{"tagNames":{"red":"Urgent","orange":"Review","blue":"Work"}}"#,
        0.,
    );
    let (quads, scale) = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        (window.painted_quads(), window.scale_factor())
    });
    let expected = tags::SWATCH_SIZE;
    let dots: Vec<_> = quads
        .into_iter()
        .filter(|q| {
            (q.bounds.size.width.0 / scale - expected).abs() < 0.5
                && (q.bounds.size.height.0 / scale - expected).abs() < 0.5
                && q.background.as_solid().is_some_and(|c| c.a >= 0.99)
        })
        .collect();
    assert_eq!(dots.len(), tags::NAMES.len(), "all 7 tag dots must paint");
    let min_radius = expected / 2. - 0.01;
    for dot in &dots {
        let r = dot.corner_radii;
        for c in [r.top_left, r.top_right, r.bottom_left, r.bottom_right] {
            assert!(c.0 / scale >= min_radius, "corner==0 mark must be circular");
        }
    }

    let (red_v, green_v, red_r, yellow_r) = view.read_with(&cx, |v, _| {
        (
            v.probe.bounds("tagNames.red:value").expect("red value"),
            v.probe.bounds("tagNames.green:value").expect("green value"),
            v.probe.bounds("row:tagNames.red").expect("red row"),
            v.probe.bounds("row:tagNames.yellow").expect("yellow row"),
        )
    });
    assert!((f32::from(red_v.right()) - f32::from(green_v.right())).abs() < 0.5);

    click(
        &mut cx,
        gpui::point(red_r.left() + gpui::px(40.), red_r.center().y),
    );
    let custom_ed = view.read_with(&cx, |v, _| v.probe.bounds("tagNames.red:editor").unwrap());
    click(
        &mut cx,
        gpui::point(yellow_r.left() + gpui::px(40.), yellow_r.center().y),
    );
    let default_ed = view.read_with(&cx, |v, _| {
        v.probe.bounds("tagNames.yellow:editor").unwrap()
    });
    assert!((f32::from(custom_ed.left()) - f32::from(default_ed.left())).abs() < 0.5);
    assert!((f32::from(custom_ed.right()) - f32::from(default_ed.right())).abs() < 0.5);
}

#[gpui::test]
fn duplicate_tag_name_keeps_editor_open_with_inline_error_and_leave_shows_notice(
    cx: &mut TestAppContext,
) {
    let (view, mut cx) = open_places_tail(cx, r#"{"tagNames":{"red":"Urgent"}}"#, 0.);
    let yellow_r = view.read_with(&cx, |v, _| v.probe.bounds("row:tagNames.yellow").unwrap());
    let normal_h = yellow_r.size.height;

    click(
        &mut cx,
        gpui::point(yellow_r.left() + gpui::px(40.), yellow_r.center().y),
    );
    cx.simulate_keystrokes("U r g e n t");
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    view.read_with(&cx, |v, _| {
        assert!(v.panel.editing_tag());
        assert_eq!(v.panel.tag_draft(), Some("Urgent"));
        assert_eq!(v.panel.tag_error(2), Some("Urgent already exists."));
        assert!(f32::from(v.probe.bounds("tagNames.yellow:error").unwrap().size.height) > 0.);
        assert!(v.probe.bounds("row:tagNames.yellow").unwrap().size.height > normal_h);
        assert_eq!(
            v.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("yellow")),
            None
        );
    });

    cx.simulate_keystrokes("backspace");
    draw(&mut cx);
    view.read_with(&cx, |v, _| {
        assert!(v.panel.editing_tag());
        assert_eq!(v.panel.tag_error(2), None);
        assert!(v.probe.bounds("tagNames.yellow:error").is_none());
    });

    cx.simulate_keystrokes("t");
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    view.read_with(&cx, |v, _| {
        assert!(!v.panel.editing_tag());
        assert_eq!(v.panel.tag_error(2), Some("Urgent already exists."));
        assert!(v.probe.bounds("tagNames.yellow:error").is_some());
        assert_eq!(
            v.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("yellow")),
            None
        );
    });

    let yellow_r = view.read_with(&cx, |v, _| v.probe.bounds("row:tagNames.yellow").unwrap());
    click(
        &mut cx,
        gpui::point(yellow_r.left() + gpui::px(40.), yellow_r.center().y),
    );
    cx.simulate_keystrokes("W a i t i n g");
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    view.read_with(&cx, |v, _| {
        assert!(!v.panel.editing_tag());
        assert_eq!(v.panel.tag_error(2), None);
        assert_eq!(
            v.panel
                .document()
                .get("tagNames")
                .and_then(|m| m.get("yellow"))
                .and_then(Json::as_str),
            Some("Waiting")
        );
    });
}
