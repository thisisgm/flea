//! Round 8 Hungarian GUI tests: 500x720 10-row/64-row unclipped compact captions and 520x720 short-label spine alignment.
use super::narrow_tests::{hidden_ids, tokyo_theme};
use super::r5_hu_tests::shipped_hu_catalog;
use super::r6_tests::make_places_json;
use super::r7_hu_tests::open_hu_shell_at;
use super::*;
use crate::g2::settings_pages::{Panel, SettingsView};
use crate::list::bench;
use flea::ui_logic_settings_pages::pages::canonical_fold;
use gpui::{px, size, Modifiers, SharedString, TextRun, Window};
use std::borrow::Cow;
use std::collections::HashSet;

pub(super) fn shape_caption_w(view: &SettingsView, text: &str, window: &Window) -> f32 {
    let shared = SharedString::from(text.to_owned());
    let run = TextRun {
        len: shared.len(),
        font: view.typeface.font.clone(),
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(shared, view.typeface.caption, &[run], None)
            .width,
    )
}

pub(super) fn open_hu_headless(
    app: &mut gpui::TestAppContext,
    hu: &Arc<flea::i18n::I18n>,
    width: f32,
    places: &str,
    query: Option<&str>,
    scroll_row: Option<&str>,
) -> gpui::WindowHandle<SettingsView> {
    let doc = flea::jsondoc::parse(&format!(r#"{{"places":{places}}}"#)).unwrap();
    let store = Box::new(crate::window::settings::SessionStore {
        document: doc,
        patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    });
    let hu_c = Arc::clone(hu);
    let win = crate::test_window::open_headless(app, size(px(width), px(720.)), |window, cx| {
        window.set_scale_factor(1.);
        let mut panel = Panel::new(store, crate::g2::settings_pages::Facts::default(), hu_c);
        panel.show_section("places");
        cx.new(|cx| {
            let mut view = SettingsView::new(panel, cx);
            view.typeface = bench::bench_typeface().at_base(20);
            if let Some(q) = query {
                view.panel.key("/", "/", false);
                for ch in q.chars() {
                    let s = ch.to_string();
                    view.panel.key(&s, &s, false);
                }
            } else {
                view.panel.side = crate::g2::settings_pages::panel::Side::Rail;
            }
            window.focus(&view.focus, cx);
            view
        })
    })
    .unwrap();
    for _ in 0..3 {
        app.run_until_parked();
        if let Some(target) = scroll_row {
            win.update(app, |view, _, _| {
                if query.is_some() {
                    if target == "END" {
                        view.panel.wheel(9999.);
                    } else {
                        let mut hit = 0usize;
                        let mut found = None;
                        for group in &view.panel.results {
                            let rows = view.panel.everything_rows(group.section);
                            if group.hits.is_empty() {
                                hit += 1;
                                continue;
                            }
                            for f in &group.hits {
                                if rows[f.row].id == target {
                                    found = Some(hit);
                                }
                                hit += 1;
                            }
                        }
                        if let Some(h) = found {
                            view.panel.hit = h;
                            view.panel.hit_moved = true;
                        } else {
                            view.panel.wheel(9999.);
                        }
                    }
                } else if let Some(idx) = view.panel.rows.iter().position(|r| r.id == target) {
                    view.panel.cursor = idx;
                    view.panel.reveal();
                }
            })
            .unwrap();
        }
        app.update_window(win.into(), |_, window, cx| {
            window.activate_window();
            window.refresh();
            window.draw(cx);
        })
        .unwrap();
    }
    win
}

pub(super) fn ten_workssd_entries() -> Vec<(String, &'static str)> {
    (1..=10usize)
        .map(|n| (format!("uuid:{n:07}0"), "WorkSSD"))
        .collect()
}

pub(super) fn sixty_four_workssd_entries() -> Vec<(String, &'static str)> {
    (1..=64usize)
        .map(|n| (format!("uuid:{n:07}0"), "WorkSSD"))
        .collect()
}

#[test]
fn hungarian_500_t20_10_row_and_64_row_captions_fit_inside_flex_cell_without_clip() {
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

    for (label, owned_entries, query) in [
        ("10-row places", ten_workssd_entries(), None),
        ("10-row search", ten_workssd_entries(), Some("Work")),
        ("64-row places", sixty_four_workssd_entries(), None),
        ("64-row search", sixty_four_workssd_entries(), Some("Work")),
    ] {
        let refs: Vec<(&str, &str)> = owned_entries
            .iter()
            .map(|(id, name)| (id.as_str(), *name))
            .collect();
        let places = make_places_json(&refs);
        let row10 = format!("hiddenDevice:{}", owned_entries[9].0);
        let scroll = if owned_entries.len() == 10 {
            Some(if query.is_some() {
                "END"
            } else {
                row10.as_str()
            })
        } else {
            None
        };
        let win = open_hu_headless(&mut app, &hu, 500., &places, query, scroll);
        let img = crate::test_window::capture(&mut app, win.into()).unwrap();
        let scale = img.width() as f32 / 500.;
        win.update(&mut app, |view, window, _| {
            let pane_w = view.panel.pane.0;
            let layouts = view.test_hidden_captions(pane_w, window);
            assert_eq!(layouts.len(), owned_entries.len(), "{label}: layout count");
            let mut seen = HashSet::with_capacity(layouts.len());
            let mut checked = 0usize;
            for (row_id, display_label, fitted_caption) in &layouts {
                let cap_w = shape_caption_w(view, fitted_caption, window);
                let cell = view.probe.bounds(&format!("{row_id}:disambig"));
                assert!(
                    cap_w <= 41.0,
                    "{label} {row_id}: caption {fitted_caption:?} shaped {cap_w:.2} px > 41.0 px line2_cap_room",
                );
                if let Some(d) = cell {
                    let s = view.probe.bounds(&format!("{row_id}:show")).unwrap();
                    let cell_w = f32::from(d.size.width);
                    assert!(
                        cap_w <= cell_w + 0.1 && d.right() <= s.left() + px(0.1),
                        "{label} {row_id}: caption {fitted_caption:?} ({cap_w:.2} px) clipped in cell {cell_w:.2} px beside Show {s:?}",
                    );
                    checked += 1;
                }
                assert!(
                    seen.insert((
                        canonical_fold(display_label),
                        canonical_fold(fitted_caption),
                    )),
                    "{label}: duplicate pair ({display_label:?}, {fitted_caption:?})",
                );
            }
            assert!(checked >= 10, "{label}: expected >= 10 measured cells, got {checked}");
            if owned_entries.len() == 10 {
                let row9 = format!("hiddenDevice:{}", owned_entries[8].0);
                let d9 = view
                    .probe
                    .clipped(&format!("{row9}:disambig"))
                    .expect("row 9 caption visible");
                let d10 = view
                    .probe
                    .clipped(&format!("{row10}:disambig"))
                    .expect("row 10 caption visible");
                assert!(
                    d9.size.height > px(10.) && d10.size.height > px(10.),
                    "{label}: rows 9 and 10 must be visible inside pane clip ({d9:?} vs {d10:?})"
                );
                assert!(
                    super::narrow_tests::boxes_differ_in_ink(&img, d9, d10, scale) > 0,
                    "{label}: row 9 (#9) and row 10 (10) caption cells must render distinct unclipped ink"
                );
            }
        })
        .unwrap();
    }
}

#[gpui::test]
fn hungarian_500_t20_10_row_restores_row_10_exact_id_in_places_and_search(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_dir, hu) = shipped_hu_catalog();
    let owned = ten_workssd_entries();
    let refs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(id, name)| (id.as_str(), *name))
        .collect();
    let places = make_places_json(&refs);
    let target_id = owned[9].0.as_str();
    let target_row = format!("hiddenDevice:{target_id}");

    for search_keys in [None, Some("/ W o r k")] {
        let scroll = search_keys.is_none().then_some(target_row.as_str());
        let (shell, mut vcx) = open_hu_shell_at(cx, &hu, 500., &places, scroll, search_keys);
        if search_keys.is_some() {
            // Scroll search results down so row 10 is visible inside the viewport.
            for _ in 0..9 {
                vcx.simulate_keystrokes("down");
            }
            native_frames(&mut vcx);
        }
        let pt = shell.read_with(&vcx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            view.probe
                .clipped(&format!("{target_row}:show"))
                .expect("row 10 Show visible")
                .center()
        });
        vcx.simulate_click(pt, Modifiers::none());
        native_frames(&mut vcx);
        let after = hidden_ids(&shell, &vcx);
        assert_eq!(after.len(), 9);
        assert!(!after.iter().any(|id| id == target_id));
        for (id, _) in &owned[..9] {
            assert!(after.iter().any(|kept| kept == id));
        }
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }
}

#[test]
fn hungarian_520_t20_short_w_and_workssd_align_show_right_edges_places_and_search() {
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

    let w_id = "uuid:11111111";
    let work_id = "uuid:22222222";
    let w_row = format!("hiddenDevice:{w_id}");
    let work_row = format!("hiddenDevice:{work_id}");
    let places = make_places_json(&[(w_id, "W"), (work_id, "WorkSSD")]);

    for (ctx, query) in [("520 hu places", None), ("520 hu search", Some("W"))] {
        let scroll = query.is_none().then_some(work_row.as_str());
        let win = open_hu_headless(&mut app, &hu, 520., &places, query, scroll);
        win.update(&mut app, |view, _, _| {
            let pane = view.probe.bounds("pane-clip").expect("pane clip");
            let show_w = view
                .probe
                .bounds(&format!("{w_row}:show"))
                .expect("W Show bounds");
            let show_work = view
                .probe
                .bounds(&format!("{work_row}:show"))
                .expect("WorkSSD Show bounds");
            let lbl_w = view
                .probe
                .bounds(&format!("{w_row}:label"))
                .expect("W label bounds");
            let delta = (f32::from(show_w.right()) - f32::from(show_work.right())).abs();
            assert!(
                delta <= 0.5,
                "{ctx}: W Show right {:?} must match WorkSSD Show right {:?} (delta {delta:.2} px > 0.5 px)",
                show_w.right(),
                show_work.right()
            );
            assert!(
                show_w.right() <= pane.right() + px(0.5)
                    && show_work.right() <= pane.right() + px(0.5),
                "{ctx}: both Show buttons must stay within pane right {:?}",
                pane.right()
            );
            assert!(
                lbl_w.right() <= show_w.left() && show_w.top() < lbl_w.bottom(),
                "{ctx}: W must stay inline beside Show without colliding ({lbl_w:?} vs {show_w:?})"
            );
        })
        .unwrap();
    }
}
