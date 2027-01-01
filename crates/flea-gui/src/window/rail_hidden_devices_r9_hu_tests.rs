//! Round 9 Hungarian GUI tests: 468x720 line-1 caption spill for 10-row/64-row fixtures and exact rows 10/11 restore.
use super::narrow_tests::{hidden_ids, tokyo_theme};
use super::r5_hu_tests::shipped_hu_catalog;
use super::r6_tests::make_places_json;
use super::r7_hu_tests::open_hu_shell_at;
use super::r8_hu_tests::{
    open_hu_headless, shape_caption_w, sixty_four_workssd_entries, ten_workssd_entries,
};
use super::*;
use flea::ui_logic_settings_pages::pages::canonical_fold;
use gpui::{px, Modifiers};
use std::borrow::Cow;
use std::collections::HashSet;

#[test]
fn hungarian_468_t20_10_and_64_row_line1_captions_fit_without_clip_and_differ_on_rows_10_11() {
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

    for (label, owned, query, pair_a, pair_b, scroll_idx) in [
        (
            "468 10-row places",
            ten_workssd_entries(),
            None,
            8usize,
            9usize,
            9usize,
        ),
        (
            "468 10-row search",
            ten_workssd_entries(),
            Some("Work"),
            8,
            9,
            9,
        ),
        (
            "468 64-row places",
            sixty_four_workssd_entries(),
            None,
            9,
            10,
            11,
        ),
        (
            "468 64-row search",
            sixty_four_workssd_entries(),
            Some("Work"),
            9,
            10,
            11,
        ),
    ] {
        let refs: Vec<(&str, &str)> = owned.iter().map(|(id, n)| (id.as_str(), *n)).collect();
        let places = make_places_json(&refs);
        let scroll_owned = format!("hiddenDevice:{}", owned[scroll_idx].0);
        let scroll_arg = if owned.len() == 10 && query.is_some() {
            "END"
        } else {
            scroll_owned.as_str()
        };
        let win = open_hu_headless(&mut app, &hu, 468., &places, query, Some(scroll_arg));
        let img = crate::test_window::capture(&mut app, win.into()).unwrap();
        let scale = img.width() as f32 / 468.;
        win.update(&mut app, |view, window, _| {
            let pane = view.probe.bounds("pane-clip").expect("pane clip");
            let layouts = view.test_hidden_captions(view.panel.pane.0, window);
            assert_eq!(layouts.len(), owned.len(), "{label}: layout count");
            let mut seen = HashSet::with_capacity(layouts.len());
            let mut checked = 0usize;
            for (row_id, display_label, fitted_caption) in &layouts {
                let cap_w = shape_caption_w(view, fitted_caption, window);
                if let Some(d) = view.probe.bounds(&format!("{row_id}:disambig")) {
                    let lbl = view.probe.bounds(&format!("{row_id}:label")).unwrap();
                    let s = view.probe.bounds(&format!("{row_id}:show")).unwrap();
                    let cell_w = f32::from(d.size.width);
                    assert!(
                        cap_w <= cell_w + 0.1 && d.right() <= pane.right() + px(0.5),
                        "{label} {row_id}: caption {fitted_caption:?} ({cap_w:.2} px) clipped in cell {cell_w:.2} px (d={d:?} pane={pane:?})"
                    );
                    assert!(
                        lbl.right() <= d.left() + px(0.1) && d.bottom() <= s.top() + px(0.5),
                        "{label} {row_id}: caption must sit beside label on line 1 above Show ({lbl:?} {d:?} {s:?})"
                    );
                    checked += 1;
                }
                assert!(
                    seen.insert((canonical_fold(display_label), canonical_fold(fitted_caption))),
                    "{label}: duplicate pair ({display_label:?}, {fitted_caption:?})"
                );
            }
            assert!(
                checked >= 5,
                "{label}: expected >= 5 measured visible cells, got {checked}"
            );
            let ra = format!("hiddenDevice:{}", owned[pair_a].0);
            let rb = format!("hiddenDevice:{}", owned[pair_b].0);
            let da = view
                .probe
                .clipped(&format!("{ra}:disambig"))
                .expect("pair_a visible");
            let db = view
                .probe
                .clipped(&format!("{rb}:disambig"))
                .expect("pair_b visible");
            assert!(
                da.size.height > px(10.) && db.size.height > px(10.),
                "{label}: compared rows must be fully visible inside pane clip ({da:?} vs {db:?})"
            );
            assert!(
                super::narrow_tests::boxes_differ_in_ink(&img, da, db, scale) > 0,
                "{label}: rows {pair_a} and {pair_b} captions must render distinct unclipped ink"
            );
        })
        .unwrap();
    }
}

#[gpui::test]
fn hungarian_468_t20_64_row_restores_rows_10_and_11_independently_places_and_search(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_dir, hu) = shipped_hu_catalog();
    let owned = sixty_four_workssd_entries();
    let refs: Vec<(&str, &str)> = owned.iter().map(|(id, n)| (id.as_str(), *n)).collect();
    let places = make_places_json(&refs);

    for (target_idx, sibling_idx) in [(9usize, 10usize), (10, 9)] {
        let target_id = owned[target_idx].0.as_str();
        let sibling_id = owned[sibling_idx].0.as_str();
        let target_row = format!("hiddenDevice:{target_id}");
        for search_keys in [None, Some("/ W o r k")] {
            let scroll = search_keys.is_none().then_some(target_row.as_str());
            let (shell, mut vcx) = open_hu_shell_at(cx, &hu, 468., &places, scroll, search_keys);
            if search_keys.is_some() {
                for _ in 0..target_idx {
                    vcx.simulate_keystrokes("down");
                }
                native_frames(&mut vcx);
            }
            let pt = shell.read_with(&vcx, |shell, cx| {
                let view = shell.settings.panel.as_ref().unwrap().read(cx);
                view.probe
                    .clipped(&format!("{target_row}:show"))
                    .expect("target Show visible")
                    .center()
            });
            vcx.simulate_click(pt, Modifiers::none());
            native_frames(&mut vcx);
            let after = hidden_ids(&shell, &vcx);
            assert_eq!(after.len(), 63);
            assert!(!after.iter().any(|id| id == target_id));
            assert!(after.iter().any(|id| id == sibling_id));
            shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
        }
    }
}
