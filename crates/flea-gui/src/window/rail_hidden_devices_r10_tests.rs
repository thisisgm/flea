//! Boundary joiner (ZWJ/ZWNJ), default-ignorable, and payload-before-decoration GUI tests for Places & Search.
use super::narrow_tests::{a11y_buttons, boxes_differ_in_ink, hidden_ids, tokyo_theme};
use super::r5_hu_tests::shipped_hu_catalog;
use super::r6_tests::{
    assert_row_fit, make_places_json, open_headless_settings, rows_differ_visually,
};
use super::r7_hu_tests::open_hu_shell_at;
use super::r7_tests::{headless_tokyo_app, open_t20_settings};
use super::r8_hu_tests::{open_hu_headless, shape_caption_w};
use super::r8_tests::{assert_invisible_pair_a11y_and_restore, assert_invisible_pair_visual};
use super::*;
use flea::ui_logic_settings_pages::pages::canonical_fold;
use gpui::{px, Modifiers};
use std::borrow::Cow;
use std::collections::HashSet;

const BOUNDARY_JOINER_PAIRS: [(&str, &str, &str); 3] = [
    ("WorkSSD", "WorkSSD\u{200d}", "trailing zwj"),
    ("WorkSSD", "WorkSSD\u{200c}", "trailing zwnj"),
    ("WorkSSD", "WorkSSD\u{00a0}\u{200d}", "nbsp+zwj suffix"),
];

#[test]
fn boundary_joiners_and_default_ignorable_places_and_search_visual_distinct_on_equal_ground() {
    for (a, b, tag) in BOUNDARY_JOINER_PAIRS {
        assert_invisible_pair_visual(a, b, None, &format!("{tag} places"));
        assert_invisible_pair_visual(a, b, Some("Work"), &format!("{tag} search"));
    }

    // Standalone U+206A and U+E0100 fall back to their record IDs with distinct ink in Places and Search.
    let mut app = headless_tokyo_app();
    for (query, ctx) in [
        (None, "default-ignorable standalone places"),
        (Some("uuid:12"), "default-ignorable standalone search"),
    ] {
        let places = if query.is_some() {
            make_places_json(&[
                ("uuid:12000000", "uuid:12000000"),
                ("uuid:12345678", "\u{206a}"),
                ("uuid:12876543", "\u{e0100}"),
            ])
        } else {
            make_places_json(&[
                ("uuid:12345678", "\u{206a}"),
                ("uuid:12876543", "\u{e0100}"),
            ])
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
                "{ctx}: standalone U+206A and U+E0100 ID fallbacks must render distinct ink"
            );
        })
        .unwrap();
    }
}

#[gpui::test]
fn boundary_joiners_and_default_ignorable_a11y_captions_and_exact_restore_places_and_search(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    for (a, b, tag) in BOUNDARY_JOINER_PAIRS {
        assert_invisible_pair_a11y_and_restore(cx, a, b, None, &format!("{tag} places"));
        assert_invisible_pair_a11y_and_restore(
            cx,
            a,
            b,
            Some("/ W o r k"),
            &format!("{tag} search"),
        );
    }

    // Standalone U+206A and U+E0100 expose ID-bearing Show names and restore independently in Places and Search.
    let id_a = "uuid:99990001";
    let id_b = "uuid:99990002";
    let places = make_places_json(&[(id_a, "\u{206a}"), (id_b, "\u{e0100}")]);
    for (search_keys, ctx) in [
        (None, "default-ignorable standalone places"),
        (
            Some("/ u u i d : 9 9 9 9"),
            "default-ignorable standalone search",
        ),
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
                "{ctx}: standalone U+206A/U+E0100 must fall back to exact IDs: {show_buttons:?}"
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

#[test]
fn hungarian_500_t20_caption_trailing_joiners_render_distinct_ink_places_and_search() {
    let theme = tokyo_theme();
    let (_dir, hu) = shipped_hu_catalog();
    let mut app = crate::test_window::headless();
    app.update(|cx| {
        cx.set_global(theme);
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });

    for (joiner, jname) in [('\u{200d}', "zwj"), ('\u{200c}', "zwnj")] {
        let id_a = "device:/dev/alpha0";
        let id_b = format!("device:/dev/beta0{joiner}");
        let row_a = format!("hiddenDevice:{id_a}");
        let row_b = format!("hiddenDevice:{id_b}");
        let places = make_places_json(&[(id_a, "WorkSSD"), (&id_b, "WorkSSD")]);

        for (ctx, query) in [
            (format!("500 hu {jname} places"), None),
            (format!("500 hu {jname} search"), Some("Work")),
        ] {
            let scroll = query.is_none().then_some(row_b.as_str());
            let win = open_hu_headless(&mut app, &hu, 500., &places, query, scroll);
            let img = crate::test_window::capture(&mut app, win.into()).unwrap();
            let scale = img.width() as f32 / 500.;
            win.update(&mut app, |view, window, _| {
                let layouts = view.test_hidden_captions(view.panel.pane.0, window);
                assert_eq!(layouts.len(), 2, "{ctx}: expected 2 hidden rows");
                for (row_id, _, fitted_caption) in &layouts {
                    let cap_w = shape_caption_w(view, fitted_caption, window);
                    let d = view
                        .probe
                        .bounds(&format!("{row_id}:disambig"))
                        .expect("caption visible");
                    let s = view.probe.bounds(&format!("{row_id}:show")).unwrap();
                    let cell_w = f32::from(d.size.width);
                    assert!(
                        cap_w <= cell_w + 0.1 && d.right() <= s.left() + px(0.1),
                        "{ctx} {row_id}: caption {fitted_caption:?} ({cap_w:.2} px) clipped in cell {cell_w:.2} px"
                    );
                }
                let da = view
                    .probe
                    .clipped(&format!("{row_a}:disambig"))
                    .expect("row_a caption visible");
                let db = view
                    .probe
                    .clipped(&format!("{row_b}:disambig"))
                    .expect("row_b caption visible");
                assert!(
                    da.size.height > px(10.) && db.size.height > px(10.),
                    "{ctx}: both caption boxes must be visible ({da:?} vs {db:?})"
                );
                assert!(
                    boxes_differ_in_ink(&img, da, db, scale) > 0,
                    "{ctx}: alpha0 and beta0+{jname} captions must render distinct ink (layouts={layouts:?})"
                );
            })
            .unwrap();
        }
    }
}

#[gpui::test]
fn hungarian_500_t20_caption_trailing_joiners_a11y_and_exact_restore_places_and_search(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_dir, hu) = shipped_hu_catalog();

    for (joiner, jname) in [('\u{200d}', "zwj"), ('\u{200c}', "zwnj")] {
        let id_a = "device:/dev/alpha0";
        let id_b = format!("device:/dev/beta0{joiner}");
        let places = make_places_json(&[(id_a, "WorkSSD"), (&id_b, "WorkSSD")]);

        for (ctx, search_keys) in [
            (format!("500 hu {jname} places"), None),
            (format!("500 hu {jname} search"), Some("/ W o r k")),
        ] {
            for (target_id, sibling_id) in [(id_a, id_b.as_str()), (id_b.as_str(), id_a)] {
                let target_row = format!("hiddenDevice:{target_id}");
                let scroll = search_keys.is_none().then_some(target_row.as_str());
                let (shell, mut vcx) =
                    open_hu_shell_at(cx, &hu, 500., &places, scroll, search_keys);
                vcx.simulate_accessibility_activation();
                native_frames(&mut vcx);
                let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
                    .into_iter()
                    .filter(|b| b.starts_with("Megjelen\u{00ed}t\u{00e9}s ("))
                    .collect();
                assert_eq!(
                    show_buttons.len(),
                    2,
                    "{ctx}: expected 2 Megjelenites Show buttons, got {show_buttons:?}"
                );
                assert!(
                    show_buttons.iter().any(|b| b.contains("alpha0"))
                        && show_buttons.iter().any(|b| b.contains("beta0")),
                    "{ctx}: Show buttons must carry distinct IDs: {show_buttons:?}"
                );
                let pt = shell.read_with(&vcx, |shell, cx| {
                    let view = shell.settings.panel.as_ref().unwrap().read(cx);
                    view.probe
                        .clipped(&format!("{target_row}:show"))
                        .expect("target Show visible")
                        .center()
                });
                vcx.simulate_click(pt, Modifiers::none());
                native_frames(&mut vcx);
                assert_eq!(
                    hidden_ids(&shell, &vcx),
                    vec![sibling_id.to_owned()],
                    "{ctx}: clicking Show for {target_id:?} must restore only {target_id:?}"
                );
                shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
            }
        }
    }
}

#[test]
fn search_cross_role_trailing_joiner_backup_and_show_backup_render_distinct_ink() {
    let mut app = headless_tokyo_app();
    let id1 = "uuid:11111111";
    let id2 = "uuid:22222222";
    let row1 = format!("hiddenDevice:{id1}");
    let row2 = format!("hiddenDevice:{id2}");
    let places = make_places_json(&[(id1, "Backup\u{200d}"), (id2, "Show (Backup)")]);
    let win = open_headless_settings(&mut app, &places, Some("Backup"), None);
    let img = crate::test_window::capture(&mut app, win.into()).unwrap();
    let scale = img.width() as f32 / 560.;
    win.update(&mut app, |view, _, _| {
        assert_row_fit(view, &row1, "cross-role zwj search");
        assert_row_fit(view, &row2, "cross-role zwj search");
        assert!(
            rows_differ_visually(view, &img, scale, &row1, &row2),
            "Backup+ZWJ and Show (Backup) rows must render distinct ink"
        );
    })
    .unwrap();
}

#[gpui::test]
fn search_cross_role_trailing_joiner_backup_and_show_backup_get_id_a11y(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let id1 = "uuid:11111111";
    let id2 = "uuid:22222222";
    let places = make_places_json(&[(id1, "Backup\u{200d}"), (id2, "Show (Backup)")]);
    let (shell, mut vcx) = open_t20_settings(cx, &places, None, Some("/ B a c k u p"));
    let backup_buttons: Vec<String> = a11y_buttons(&mut vcx)
        .into_iter()
        .filter(|b| canonical_fold(b).contains("backup"))
        .collect();
    assert_eq!(
        backup_buttons.len(),
        4,
        "expected 4 Backup Search Role::Button controls, got {backup_buttons:?}"
    );
    let id1_count = backup_buttons.iter().filter(|b| b.contains(id1)).count();
    let id2_count = backup_buttons.iter().filter(|b| b.contains(id2)).count();
    assert_eq!(
        (id1_count, id2_count),
        (2, 2),
        "both Backup+ZWJ and Show (Backup) must receive ID-bearing row and Show names: {backup_buttons:?}"
    );
    let distinct: HashSet<String> = backup_buttons.iter().map(|b| canonical_fold(b)).collect();
    assert_eq!(
        distinct.len(),
        4,
        "all 4 cross-role buttons must have distinct folded names: {backup_buttons:?}"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

fn search_a11y_payload_key(label: &str) -> String {
    let fold_drive = |drive: &str| {
        if let Some((name, rest)) = drive.split_once(", ") {
            format!("{}, {}", canonical_fold(name), canonical_fold(rest))
        } else {
            canonical_fold(drive)
        }
    };
    if let Some(inner) = label
        .strip_prefix("Show (")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        format!("show ({})", fold_drive(inner))
    } else {
        fold_drive(label)
    }
}

#[gpui::test]
fn search_cross_role_literal_joiner_inside_show_wrapper_get_distinct_id_a11y(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let id1 = "uuid:11111111";
    let id2 = "uuid:22222222";
    for (joiner, tag) in [('\u{200d}', "zwj"), ('\u{200c}', "zwnj")] {
        let drive1 = format!("Backup{joiner}");
        let drive2 = format!("Show (Backup{joiner})");
        let places = make_places_json(&[(id1, &drive1), (id2, &drive2)]);
        let (shell, mut vcx) = open_t20_settings(cx, &places, None, Some("/ B a c k u p"));
        let backup_buttons: Vec<String> = a11y_buttons(&mut vcx)
            .into_iter()
            .filter(|b| canonical_fold(b).contains("backup"))
            .collect();
        assert_eq!(
            backup_buttons.len(),
            4,
            "{tag}: expected 4 Backup Search Role::Button controls, got {backup_buttons:?}"
        );
        let id1_count = backup_buttons.iter().filter(|b| b.contains(id1)).count();
        let id2_count = backup_buttons.iter().filter(|b| b.contains(id2)).count();
        assert_eq!(
            (id1_count, id2_count),
            (2, 2),
            "{tag}: both Backup+joiner and Show (Backup+joiner) must receive ID-bearing names: {backup_buttons:?}"
        );
        let whole_keys: HashSet<String> =
            backup_buttons.iter().map(|b| canonical_fold(b)).collect();
        let payload_keys: HashSet<String> = backup_buttons
            .iter()
            .map(|b| search_a11y_payload_key(b))
            .collect();
        assert_eq!(
            whole_keys.len(),
            4,
            "{tag}: all 4 buttons must have distinct whole-name folds: {backup_buttons:?}"
        );
        assert_eq!(
            payload_keys.len(),
            4,
            "{tag}: all 4 buttons must have distinct payload keys: {backup_buttons:?}"
        );
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }
}
