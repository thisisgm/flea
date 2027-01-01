//! Round 8 GUI tests: invisible Unicode spacing (NBSP/ZWSP), ZWSP-only ID fallback, and unified Search a11y.
use super::narrow_tests::{a11y_buttons, hidden_ids};
use super::r6_tests::{
    assert_row_fit, make_places_json, open_headless_settings, rows_differ_visually,
};
use super::r7_tests::{headless_tokyo_app, open_t20_settings};
use super::*;
use flea::ui_logic_settings_pages::pages::canonical_fold;
use gpui::Modifiers;
use std::collections::HashSet;

const INV_A_ID: &str = "uuid:12345678";
const INV_B_ID: &str = "uuid:87654321";
const INV_ANCHOR_ID: &str = "uuid:00000001";
const INV_A_ROW: &str = "hiddenDevice:uuid:12345678";
const INV_B_ROW: &str = "hiddenDevice:uuid:87654321";

pub(super) fn assert_invisible_pair_visual(
    label_a: &str,
    label_b: &str,
    query: Option<&str>,
    ctx: &str,
) {
    let mut app = headless_tokyo_app();
    let places = if query.is_some() {
        make_places_json(&[
            (INV_ANCHOR_ID, "Work Anchor"),
            (INV_A_ID, label_a),
            (INV_B_ID, label_b),
        ])
    } else {
        make_places_json(&[(INV_A_ID, label_a), (INV_B_ID, label_b)])
    };
    let scroll_last = query.is_none().then_some(INV_B_ROW);
    let window = open_headless_settings(&mut app, &places, query, scroll_last);
    let img = crate::test_window::capture(&mut app, window.into()).unwrap();
    let scale = img.width() as f32 / 560.;
    window
        .update(&mut app, |view, _, _| {
            assert_row_fit(view, INV_A_ROW, ctx);
            assert_row_fit(view, INV_B_ROW, ctx);
            assert!(
                view.probe.bounds(&format!("{INV_A_ROW}:disambig")).is_some()
                    && view.probe.bounds(&format!("{INV_B_ROW}:disambig")).is_some(),
                "{ctx}: {label_a:?} vs {label_b:?} must render ID captions"
            );
            assert!(
                rows_differ_visually(view, &img, scale, INV_A_ROW, INV_B_ROW),
                "{ctx}: {label_a:?} vs {label_b:?} must render distinct ink on equal unfocused ground"
            );
        })
        .unwrap();
}

pub(super) fn assert_invisible_pair_a11y_and_restore(
    cx: &mut TestAppContext,
    label_a: &str,
    label_b: &str,
    search_keys: Option<&str>,
    ctx: &str,
) {
    let places = if search_keys.is_some() {
        make_places_json(&[
            (INV_ANCHOR_ID, "Work Anchor"),
            (INV_A_ID, label_a),
            (INV_B_ID, label_b),
        ])
    } else {
        make_places_json(&[(INV_A_ID, label_a), (INV_B_ID, label_b)])
    };
    let expected_count = if search_keys.is_some() { 3 } else { 2 };
    for (target_id, sibling_id) in [(INV_A_ID, INV_B_ID), (INV_B_ID, INV_A_ID)] {
        let target_row = format!("hiddenDevice:{target_id}");
        let scroll = search_keys.is_none().then_some(target_row.as_str());
        let (shell, mut vcx) = open_t20_settings(cx, &places, scroll, search_keys);
        let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
            .into_iter()
            .filter(|b| b.starts_with("Show ("))
            .collect();
        let folded: HashSet<String> = show_buttons
            .iter()
            .map(|b| {
                canonical_fold(b)
                    .replace('\u{00a0}', " ")
                    .replace('\u{200b}', "")
            })
            .collect();
        assert_eq!(
            folded.len(),
            expected_count,
            "{ctx}: Show buttons must have {expected_count} distinct visual-fold names: {show_buttons:?}"
        );
        assert!(
            show_buttons.iter().any(|b| b.contains("12345678"))
                && show_buttons.iter().any(|b| b.contains("87654321")),
            "{ctx}: invisible-spacing siblings must include disambiguating IDs in Show names: {show_buttons:?}"
        );
        let pt = shell.read_with(&vcx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            view.probe
                .bounds(&format!("{target_row}:show"))
                .unwrap()
                .center()
        });
        vcx.simulate_click(pt, Modifiers::none());
        native_frames(&mut vcx);
        let after = hidden_ids(&shell, &vcx);
        assert_eq!(after.len(), expected_count - 1);
        assert!(!after.iter().any(|id| id == target_id));
        assert!(after.iter().any(|id| id == sibling_id));
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }
}

#[test]
fn invisible_nbsp_and_zwsp_places_visual_distinct_on_equal_ground() {
    assert_invisible_pair_visual("Work SSD", "Work\u{00a0}SSD", None, "nbsp places");
    assert_invisible_pair_visual("WorkSSD", "Work\u{200b}SSD", None, "zwsp places");
}

#[test]
fn invisible_nbsp_and_zwsp_search_visual_distinct_on_equal_ground() {
    assert_invisible_pair_visual("Work SSD", "Work\u{00a0}SSD", Some("Work"), "nbsp search");
    assert_invisible_pair_visual("WorkSSD", "Work\u{200b}SSD", Some("Work"), "zwsp search");
}

#[gpui::test]
fn invisible_nbsp_zwsp_and_zwsp_only_places_a11y_and_exact_restore(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_invisible_pair_a11y_and_restore(cx, "Work SSD", "Work\u{00a0}SSD", None, "nbsp places");
    assert_invisible_pair_a11y_and_restore(cx, "WorkSSD", "Work\u{200b}SSD", None, "zwsp places");

    // A ZWSP-only label falls back to its record ID and exposes a meaningful Show name.
    let zwsp_id = "uuid:99990000";
    let zwsp_row = format!("hiddenDevice:{zwsp_id}");
    let places = make_places_json(&[(zwsp_id, "\u{200b}")]);
    let (shell, mut vcx) = open_t20_settings(cx, &places, Some(&zwsp_row), None);
    let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
        .into_iter()
        .filter(|b| b.starts_with("Show ("))
        .collect();
    assert_eq!(
        show_buttons,
        vec![format!("Show ({zwsp_id})")],
        "ZWSP-only label must fall back to drive ID in Places"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn invisible_nbsp_and_zwsp_search_a11y_and_exact_restore(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_invisible_pair_a11y_and_restore(
        cx,
        "Work SSD",
        "Work\u{00a0}SSD",
        Some("/ W o r k"),
        "nbsp search",
    );
    assert_invisible_pair_a11y_and_restore(
        cx,
        "WorkSSD",
        "Work\u{200b}SSD",
        Some("/ W o r k"),
        "zwsp search",
    );
}

#[gpui::test]
fn search_unified_a11y_separates_backup_show_and_show_backup_row_buttons(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let id1 = "uuid:11111111";
    let id2 = "uuid:22222222";
    let row1 = format!("hiddenDevice:{id1}");
    let row2 = format!("hiddenDevice:{id2}");
    let places = make_places_json(&[(id1, "Backup"), (id2, "Show (Backup)")]);

    // 1. Inspect the full Search a11y button tree without filtering on "Show (".
    let (shell, mut vcx) = open_t20_settings(cx, &places, None, Some("/ B a c k u p"));
    let all_buttons = a11y_buttons(&mut vcx);
    let backup_buttons: Vec<String> = all_buttons
        .iter()
        .filter(|b| canonical_fold(b).contains("backup"))
        .cloned()
        .collect();
    let folded: HashSet<String> = backup_buttons.iter().map(|b| canonical_fold(b)).collect();
    assert_eq!(
        backup_buttons.len(),
        4,
        "expected 4 Backup Search Role::Button controls (2 rows + 2 Show), got {backup_buttons:?}"
    );
    assert_eq!(
        folded.len(),
        4,
        "all 4 Search Role::Button names must be strictly distinct under canonical_fold: {backup_buttons:?}"
    );

    // 2. Clicking row 2's outer row button opens Places on uuid:22222222 without restoring either ID.
    let row2_pt = shell.read_with(&vcx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        view.probe
            .bounds(&format!("{row2}:label"))
            .unwrap()
            .center()
    });
    vcx.simulate_click(row2_pt, Modifiers::none());
    native_frames(&mut vcx);
    shell.read_with(&vcx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert!(
            !panel.searching(),
            "outer row click must exit Search and open Places"
        );
        assert_eq!(panel.section, "places");
        assert_eq!(
            panel.rows[panel.cursor].id, row2,
            "outer row click must focus uuid:22222222 in Places"
        );
    });
    assert_eq!(
        hidden_ids(&shell, &vcx),
        vec![id1.to_owned(), id2.to_owned()],
        "outer row click must not restore any hidden drive"
    );

    // 3. Re-search "Backup" and click row 1's inner Show button -> restores uuid:11111111 only.
    vcx.simulate_keystrokes("/ B a c k u p");
    native_frames(&mut vcx);
    let row1_show_pt = shell.read_with(&vcx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        view.probe.bounds(&format!("{row1}:show")).unwrap().center()
    });
    vcx.simulate_click(row1_show_pt, Modifiers::none());
    native_frames(&mut vcx);
    assert_eq!(
        hidden_ids(&shell, &vcx),
        vec![id2.to_owned()],
        "row 1 Show click must restore uuid:11111111 while keeping uuid:22222222 hidden"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

#[test]
fn boundary_nbsp_zwsp_and_u2063_places_and_search_visual_distinct_on_equal_ground() {
    for (a, b, tag) in [
        ("WorkSSD", "WorkSSD\u{00a0}\u{200b}", "nbsp+zwsp suffix"),
        ("WorkSSD", "Work\u{2063}SSD", "u2063 separator"),
    ] {
        assert_invisible_pair_visual(a, b, None, &format!("{tag} places"));
        assert_invisible_pair_visual(a, b, Some("Work"), &format!("{tag} search"));
    }
    // Standalone U+2063 and U+200D fall back to their record IDs with distinct ink in Places and Search.
    let mut app = headless_tokyo_app();
    for (query, ctx) in [
        (None, "standalone places"),
        (Some("uuid:12"), "standalone search"),
    ] {
        let places = if query.is_some() {
            make_places_json(&[
                ("uuid:12000000", "uuid:12000000"),
                ("uuid:12345678", "\u{2063}"),
                ("uuid:12876543", "\u{200d}"),
            ])
        } else {
            make_places_json(&[("uuid:12345678", "\u{2063}"), ("uuid:12876543", "\u{200d}")])
        };
        let row_a = "hiddenDevice:uuid:12345678";
        let row_b = "hiddenDevice:uuid:12876543";
        let scroll = query.is_none().then_some(row_b);
        let win = open_headless_settings(&mut app, &places, query, scroll);
        let img = crate::test_window::capture(&mut app, win.into()).unwrap();
        let scale = img.width() as f32 / 560.;
        win.update(&mut app, |view, _, _| {
            assert_row_fit(view, row_a, ctx);
            assert_row_fit(view, row_b, ctx);
            assert!(
                rows_differ_visually(view, &img, scale, row_a, row_b),
                "{ctx}: standalone U+2063 and U+200D ID fallbacks must render distinct ink"
            );
        })
        .unwrap();
    }
}

#[gpui::test]
fn boundary_nbsp_zwsp_u2063_and_standalone_a11y_and_exact_restore_places_and_search(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    for (a, b, tag) in [
        ("WorkSSD", "WorkSSD\u{00a0}\u{200b}", "nbsp+zwsp suffix"),
        ("WorkSSD", "Work\u{2063}SSD", "u2063 separator"),
    ] {
        assert_invisible_pair_a11y_and_restore(cx, a, b, None, &format!("{tag} places"));
        assert_invisible_pair_a11y_and_restore(
            cx,
            a,
            b,
            Some("/ W o r k"),
            &format!("{tag} search"),
        );
    }
    // Standalone U+2063 and U+200D expose ID-bearing Show names and restore independently in Places and Search.
    let id_a = "uuid:99990001";
    let id_b = "uuid:99990002";
    let places = make_places_json(&[(id_a, "\u{2063}"), (id_b, "\u{200d}")]);
    for (search_keys, ctx) in [
        (None, "standalone places"),
        (Some("/ u u i d : 9 9 9 9"), "standalone search"),
    ] {
        for (target_id, sibling_id) in [(id_a, id_b), (id_b, id_a)] {
            let target_row = format!("hiddenDevice:{target_id}");
            let scroll = search_keys.is_none().then_some(target_row.as_str());
            let (shell, mut vcx) = open_t20_settings(cx, &places, scroll, search_keys);
            let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
                .into_iter()
                .filter(|b| b.starts_with("Show ("))
                .collect();
            assert_eq!(
                show_buttons,
                vec![format!("Show ({id_a})"), format!("Show ({id_b})")],
                "{ctx}: standalone U+2063/U+200D must fall back to exact IDs: {show_buttons:?}"
            );
            let pt = shell.read_with(&vcx, |shell, cx| {
                let view = shell.settings.panel.as_ref().unwrap().read(cx);
                view.probe
                    .bounds(&format!("{target_row}:show"))
                    .unwrap()
                    .center()
            });
            vcx.simulate_click(pt, Modifiers::none());
            native_frames(&mut vcx);
            assert_eq!(
                hidden_ids(&shell, &vcx),
                vec![sibling_id.to_owned()],
                "{ctx}: clicking Show for {target_id} must restore only {target_id}"
            );
            shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
        }
    }
}
