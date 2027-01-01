//! Live GPUI interaction, accessibility, pointer-room, scroll-reveal, and tag-edit settlement tests for Hidden Drives.
use super::*;
use flea::jsondoc::Json;
use gpui::{point, px, size, Modifiers, MouseButton};

fn a11y_buttons(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let tree = flea::jsondoc::parse(&window.debug_a11y_tree_json().expect("a11y tree"))
            .expect("tree json");
        tree.get("nodes")
            .and_then(Json::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(_, node)| {
                let aria = node.get("aria")?;
                (aria.get("role").and_then(Json::as_str) == Some("Button"))
                    .then(|| aria.get("label").and_then(Json::as_str).map(str::to_owned))
                    .flatten()
            })
            .collect()
    })
}

fn hidden_ids(shell: &Entity<Shell>, cx: &VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        flea::ui_logic_device_rail::hidden::hidden_devices(&shell.launch.settings.data)
            .into_iter()
            .map(|d| d.id)
            .collect()
    })
}

#[gpui::test]
fn clicking_hidden_device_label_settles_tag_edit_and_transfers_keyboard_focus(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"WorkSSD"}]}"#;
    let (shell, _service, mut cx) = root_with(cx, places, MULTI_DRIVE);
    cx.simulate_accessibility_activation();
    open_places_settings(&shell, &mut cx);

    // Start editing Red under Tag Names and type a draft.
    cx.update(|window, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            let red_idx = view
                .panel
                .rows
                .iter()
                .position(|r| r.id == "tagNames.red")
                .expect("Red tag row");
            view.panel.begin_tag_edit(red_idx);
            view.panel.tag_draft_changed("Urgent".into());
            window.focus(&view.focus, cx);
            cx.notify();
        });
    });
    native_frames(&mut cx);

    let row_id = "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777";
    let label_pt = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(view.panel.editing_tag());
        let row_bounds = view
            .probe
            .bounds(&format!("row:{row_id}"))
            .expect("WorkSSD row bounds");
        point(row_bounds.left() + px(48.), row_bounds.center().y)
    });

    // Click WorkSSD's row label (outside Show): settles Red edit and focuses WorkSSD without restoring.
    cx.simulate_click(label_pt, Modifiers::none());
    native_frames(&mut cx);

    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(
            !view.panel.editing_tag(),
            "label click settled active tag edit"
        );
        assert_eq!(view.panel.rows[view.panel.cursor].id, row_id);
        let custom =
            flea::ui_logic_rail_places::tagnames::custom_names(&shell.launch.settings.data);
        assert_eq!(custom[0].as_deref(), Some("Urgent"), "Red draft committed");
    });
    assert_eq!(
        hidden_ids(&shell, &cx),
        vec!["partuuid:aaaa1111-2222-3333-4444-555566667777"],
        "label click must only focus WorkSSD, never restore it"
    );

    // Next Enter operates on focused WorkSSD and restores it.
    cx.simulate_keystrokes("enter");
    native_frames(&mut cx);
    assert!(hidden_ids(&shell, &cx).is_empty());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn show_button_pointer_drag_out_and_partial_scroll_24px_guard(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = concat!(
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
        r#"{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"WorkSSD"},"#,
        r#"{"id":"partuuid:bbbb1111-2222-3333-4444-555566667777","label":"MediaDrive"}"#,
        r#"]}"#,
    );
    let (shell, _service, mut cx) = root_with(cx, places, MULTI_DRIVE);
    cx.simulate_accessibility_activation();
    open_places_settings(&shell, &mut cx);

    let show_key = "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777:show";
    let work_bounds = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        view.probe.bounds(show_key).expect("Show button bounds")
    });

    // Pointer press then drag-out cancels without restoring.
    cx.simulate_mouse_down(work_bounds.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(work_bounds.left() - px(60.), work_bounds.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(work_bounds.left() - px(60.), work_bounds.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    native_frames(&mut cx);
    assert_eq!(
        hidden_ids(&shell, &cx).len(),
        2,
        "drag-out must not activate Show"
    );

    // Scroll so only ~18 px of the 26 px Show button remain visible (< 24 px) -> mouse click rejected.
    cx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            let row_idx = view
                .panel
                .rows
                .iter()
                .position(|r| r.id == "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777")
                .unwrap();
            let heights = view.panel.heights();
            let row_top: f32 = heights.iter().take(row_idx).sum();
            // 38 px row, 26 px button starts at row_top + 6. Scrolling to row_top + 14 leaves 18 px of button and 24 px of row.
            view.panel.scroll = row_top + 14.;
            cx.notify();
        });
    });
    native_frames(&mut cx);

    let sliver_pt = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let clipped = view.probe.clipped(show_key).expect("clipped Show bounds");
        assert!(
            f32::from(clipped.size.height) > 10. && f32::from(clipped.size.height) < 24.,
            "expected partial button height in (10, 24), got {:?}",
            clipped.size.height
        );
        clipped.center()
    });
    cx.simulate_click(sliver_pt, Modifiers::none());
    native_frames(&mut cx);
    assert_eq!(
        hidden_ids(&shell, &cx).len(),
        2,
        "partially clipped Show button (<24 px) must reject mouse activation"
    );

    // Reveal fully (>= 24 px) -> clean mouse click restores WorkSSD.
    cx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            let row_idx = view
                .panel
                .rows
                .iter()
                .position(|r| r.id == "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777")
                .unwrap();
            view.panel.cursor = row_idx;
            view.panel.reveal();
            cx.notify();
        });
    });
    native_frames(&mut cx);
    let full_pt = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let clipped = view.probe.clipped(show_key).expect("full Show bounds");
        assert!(f32::from(clipped.size.height) >= 24.);
        clipped.center()
    });
    cx.simulate_click(full_pt, Modifiers::none());
    native_frames(&mut cx);
    assert_eq!(
        hidden_ids(&shell, &cx),
        vec!["partuuid:bbbb1111-2222-3333-4444-555566667777"]
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn settings_search_exposes_disambiguated_accessible_show_buttons_and_clicks(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = concat!(
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
        r#"{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"Backup"},"#,
        r#"{"id":"partuuid:bbbb1111-2222-3333-4444-555566667777","label":"Backup"}"#,
        r#"]}"#,
    );
    let (shell, _service, mut cx) = root_with(cx, places, MULTI_DRIVE);
    cx.simulate_accessibility_activation();
    open_places_settings(&shell, &mut cx);

    // Search Settings for "Backup" via real keyboard input.
    cx.simulate_keystrokes("/ B a c k u p");
    native_frames(&mut cx);

    let buttons = a11y_buttons(&mut cx);
    assert!(
        buttons.iter().any(|l| l == "Show (Backup, aaaa1111)"),
        "search must expose accessible Show button for first Backup: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Show (Backup, bbbb1111)"),
        "search must expose accessible Show button for second Backup: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Backup, aaaa1111"),
        "search must keep separate outer open-result action: {buttons:?}"
    );

    // Clicking Show inside search results restores only the first Backup while keeping search open.
    let show_pt = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        view.probe
            .bounds("hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777:show")
            .expect("search Show bounds")
            .center()
    });
    cx.simulate_click(show_pt, Modifiers::none());
    native_frames(&mut cx);
    assert_eq!(
        hidden_ids(&shell, &cx),
        vec!["partuuid:bbbb1111-2222-3333-4444-555566667777"]
    );
    assert!(
        shell.read_with(&cx, |shell, cx| shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .panel
            .searching()),
        "search stays open after clicking Show in search results"
    );

    // Clicking the outer result row for the second Backup opens Places without unhiding it.
    let outer_pt = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let b = view
            .probe
            .bounds("row:hiddenDevice:partuuid:bbbb1111-2222-3333-4444-555566667777")
            .expect("outer result row bounds");
        point(b.left() + px(48.), b.center().y)
    });
    cx.simulate_click(outer_pt, Modifiers::none());
    native_frames(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert!(!panel.searching(), "outer row click opens Places section");
        assert_eq!(panel.section, "places");
    });
    assert_eq!(
        hidden_ids(&shell, &cx),
        vec!["partuuid:bbbb1111-2222-3333-4444-555566667777"],
        "outer result click navigates without unhiding"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn scrolled_away_hidden_device_reveals_first_on_enter_and_space(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = concat!(
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
        r#"{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"WorkSSD"},"#,
        r#"{"id":"partuuid:bbbb1111-2222-3333-4444-555566667777","label":"MediaDrive"}"#,
        r#"]}"#,
    );
    let (shell, _service, mut cx) = root_with(cx, places, MULTI_DRIVE);
    cx.simulate_resize(size(px(560.), px(720.)));
    open_places_settings(&shell, &mut cx);

    for (key, target_id, expected_after) in [
        (
            "enter",
            "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777",
            1usize,
        ),
        (
            "space",
            "hiddenDevice:partuuid:bbbb1111-2222-3333-4444-555566667777",
            0usize,
        ),
    ] {
        // Focus target row, then scroll pane back to top so the row sits off-screen below.
        cx.update(|window, cx| {
            let panel = shell.read(cx).settings.panel.clone().unwrap();
            panel.update(cx, |view, cx| {
                let idx = view
                    .panel
                    .rows
                    .iter()
                    .position(|r| r.id == target_id)
                    .unwrap();
                view.panel.side = crate::g2::settings_pages::panel::Side::Pane;
                view.panel.cursor = idx;
                view.panel.scroll = 0.;
                window.focus(&view.focus, cx);
                cx.notify();
            });
        });
        native_frames(&mut cx);
        let before_count = hidden_ids(&shell, &cx).len();

        // First press reveals the scrolled-away row without restoring it.
        cx.simulate_keystrokes(key);
        native_frames(&mut cx);
        assert_eq!(
            hidden_ids(&shell, &cx).len(),
            before_count,
            "first {key} on scrolled-away row must reveal without restoring"
        );
        let scrolled = shell.read_with(&cx, |shell, cx| {
            shell.settings.panel.as_ref().unwrap().read(cx).panel.scroll
        });
        assert!(scrolled > 0., "first {key} must scroll to reveal the row");

        // Second press now that it is visible restores the drive.
        cx.simulate_keystrokes(key);
        native_frames(&mut cx);
        assert_eq!(
            hidden_ids(&shell, &cx).len(),
            expected_after,
            "second {key} once visible must restore the drive"
        );
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
