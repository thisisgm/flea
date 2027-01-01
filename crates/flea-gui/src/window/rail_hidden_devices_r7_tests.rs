//! Round 7 GUI tests: NFC/NFD canonical equivalence and 3-row serialized accessible-name collision.
use super::narrow_tests::{a11y_buttons, hidden_ids, tokyo_theme};
use super::r6_tests::{
    assert_row_fit, make_places_json, open_headless_settings, rows_differ_visually,
};
use super::*;
use crate::list::bench;
use flea::ui_logic_settings_pages::pages::canonical_fold;
use gpui::{px, size, Modifiers};
use std::borrow::Cow;
use std::collections::HashSet;

const CAFE_NFC_ID: &str = "partuuid:11111111-2222-3333-4444-555566661111";
const CAFE_NFD_ID: &str = "partuuid:11111111-2222-3333-4444-555566662222";
const CAFE_ANCHOR_ID: &str = "partuuid:00000000-0000-0000-0000-0000000000c1";
const CAFE_NFC_ROW: &str = "hiddenDevice:partuuid:11111111-2222-3333-4444-555566661111";
const CAFE_NFD_ROW: &str = "hiddenDevice:partuuid:11111111-2222-3333-4444-555566662222";

const COLLIDE_A11Y_ENTRIES: &[(&str, &str)] = &[
    ("uuid:12345678", "Backup"),
    ("uuid:87654321", "Backup"),
    ("uuid:abcdef01", "Backup, 12345678"),
];

pub(super) fn headless_tokyo_app() -> gpui::TestAppContext {
    let theme = tokyo_theme();
    let app = crate::test_window::headless();
    app.update(|cx| {
        cx.set_global(theme);
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    app
}

pub(super) fn open_t20_settings(
    cx: &mut TestAppContext,
    places: &str,
    scroll_row: Option<&str>,
    search_keys: Option<&str>,
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, _service, mut vcx) = root_with(cx, places, MULTI_DRIVE);
    vcx.simulate_accessibility_activation();
    vcx.simulate_resize(size(px(560.), px(720.)));
    open_places_settings(&shell, &mut vcx);
    vcx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            view.typeface = bench::bench_typeface().at_base(20);
            if let Some(target) = scroll_row {
                let idx = view.panel.rows.iter().position(|r| r.id == target).unwrap();
                view.panel.cursor = idx;
                view.panel.reveal();
            }
            cx.notify();
        });
    });
    native_frames(&mut vcx);
    if let Some(keys) = search_keys {
        vcx.simulate_keystrokes(keys);
        native_frames(&mut vcx);
    }
    (shell, vcx)
}

fn assert_cafe_visual(places: &str, query: Option<&str>, ctx: &str) {
    let mut app = headless_tokyo_app();
    let scroll_last = query.is_none().then_some(CAFE_NFD_ROW);
    let window = open_headless_settings(&mut app, places, query, scroll_last);
    let img = crate::test_window::capture(&mut app, window.into()).unwrap();
    let scale = img.width() as f32 / 560.;
    window
        .update(&mut app, |view, _, _| {
            assert_row_fit(view, CAFE_NFC_ROW, ctx);
            assert_row_fit(view, CAFE_NFD_ROW, ctx);
            assert!(
                rows_differ_visually(view, &img, scale, CAFE_NFC_ROW, CAFE_NFD_ROW),
                "{ctx}: NFC and NFD Cafe rows must differ visually on equal unfocused ground"
            );
        })
        .unwrap();
}

#[test]
fn nfc_nfd_cafe_places_visual_distinct_on_equal_unfocused_ground() {
    let places = make_places_json(&[(CAFE_NFC_ID, "Caf\u{00e9}"), (CAFE_NFD_ID, "Cafe\u{0301}")]);
    assert_cafe_visual(&places, None, "cafe places");
}

#[test]
fn nfc_nfd_cafe_search_visual_distinct_on_equal_unfocused_ground() {
    let places = make_places_json(&[
        (CAFE_ANCHOR_ID, "Caf Anchor"),
        (CAFE_NFC_ID, "Caf\u{00e9}"),
        (CAFE_NFD_ID, "Cafe\u{0301}"),
    ]);
    assert_cafe_visual(&places, Some("Caf"), "cafe search");
}

#[gpui::test]
fn nfc_nfd_cafe_places_a11y_distinct_and_exact_restore(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = make_places_json(&[(CAFE_NFC_ID, "Caf\u{00e9}"), (CAFE_NFD_ID, "Cafe\u{0301}")]);
    let (shell, mut vcx) = open_t20_settings(cx, &places, Some(CAFE_NFD_ROW), None);
    let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
        .into_iter()
        .filter(|b| b.starts_with("Show ("))
        .collect();
    let folded: HashSet<String> = show_buttons.iter().map(|b| canonical_fold(b)).collect();
    assert_eq!(
        folded.len(),
        2,
        "Places NFC/NFD Cafe Show buttons must have 2 distinct normalized a11y names: {show_buttons:?}"
    );
    let pt = shell.read_with(&vcx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        view.probe
            .bounds(&format!("{CAFE_NFD_ROW}:show"))
            .unwrap()
            .center()
    });
    vcx.simulate_click(pt, Modifiers::none());
    native_frames(&mut vcx);
    assert_eq!(hidden_ids(&shell, &vcx), vec![CAFE_NFC_ID.to_owned()]);
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn nfc_nfd_cafe_search_a11y_distinct_and_exact_restore(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = make_places_json(&[
        (CAFE_ANCHOR_ID, "Caf Anchor"),
        (CAFE_NFC_ID, "Caf\u{00e9}"),
        (CAFE_NFD_ID, "Cafe\u{0301}"),
    ]);
    let (shell, mut scx) = open_t20_settings(cx, &places, None, Some("/ C a f"));
    let show_buttons: Vec<String> = a11y_buttons(&mut scx)
        .into_iter()
        .filter(|b| b.starts_with("Show ("))
        .collect();
    let folded: HashSet<String> = show_buttons.iter().map(|b| canonical_fold(b)).collect();
    assert_eq!(
        folded.len(),
        3,
        "Search NFC/NFD Cafe Show buttons must have 3 distinct normalized a11y names: {show_buttons:?}"
    );
    let pt = shell.read_with(&scx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        view.probe
            .bounds(&format!("{CAFE_NFD_ROW}:show"))
            .unwrap()
            .center()
    });
    scx.simulate_click(pt, Modifiers::none());
    native_frames(&mut scx);
    let after = hidden_ids(&shell, &scx);
    assert_eq!(after.len(), 2);
    assert!(after.iter().any(|id| id == CAFE_NFC_ID));
    assert!(!after.iter().any(|id| id == CAFE_NFD_ID));
    shell.update(&mut scx, |shell, _| shell.stop_for_app_quit());
}

fn assert_three_row_a11y_and_restore(cx: &mut TestAppContext, search_keys: Option<&str>) {
    let places = make_places_json(COLLIDE_A11Y_ENTRIES);
    for (target_id, _) in COLLIDE_A11Y_ENTRIES {
        let target_row = format!("hiddenDevice:{target_id}");
        let scroll = search_keys.is_none().then_some(target_row.as_str());
        let (shell, mut vcx) = open_t20_settings(cx, &places, scroll, search_keys);
        let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
            .into_iter()
            .filter(|b| b.starts_with("Show ("))
            .collect();
        let folded: HashSet<String> = show_buttons.iter().map(|b| canonical_fold(b)).collect();
        assert_eq!(
            folded.len(),
            3,
            "3-row serialized collision (search={}) must expose 3 distinct a11y names, got {show_buttons:?}",
            search_keys.is_some()
        );
        assert!(
            show_buttons
                .iter()
                .any(|b| b == "Show (Backup, uuid:12345678)"),
            "expected full-ID disambiguated row 1 in {show_buttons:?}"
        );
        assert!(
            show_buttons
                .iter()
                .any(|b| b == "Show (Backup, 12345678, uuid:abcdef01)"),
            "expected full-ID disambiguated row 3 in {show_buttons:?}"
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
        assert_eq!(after.len(), 2);
        assert!(!after.iter().any(|id| id == target_id));
        for (other_id, _) in COLLIDE_A11Y_ENTRIES {
            if other_id != target_id {
                assert!(after.iter().any(|id| id == other_id));
            }
        }
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a11y_serialized_collision_three_row_places_unique_and_exact_restore(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_three_row_a11y_and_restore(cx, None);
}

#[gpui::test]
fn a11y_serialized_collision_three_row_search_unique_and_exact_restore(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_three_row_a11y_and_restore(cx, Some("/ B a c k u p"));
}
