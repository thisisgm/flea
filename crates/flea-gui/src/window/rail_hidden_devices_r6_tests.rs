//! Narrow 560x720 text-20 3-way & 4-way distinctness, post-restore persistence, and single-pass layout tests.
use super::narrow_tests::{a11y_buttons, boxes_differ_in_ink, hidden_ids, tokyo_theme};
use super::*;
use crate::g2::settings_pages::{Panel, SettingsView};
use crate::list::bench;
use gpui::{px, size, Modifiers};
use std::borrow::Cow;

pub(super) fn make_places_json(entries: &[(&str, &str)]) -> String {
    let items: Vec<String> = entries
        .iter()
        .map(|(id, label)| format!(r#"{{"id":"{id}","label":"{label}"}}"#))
        .collect();
    format!(
        r#"{{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{}]}}"#,
        items.join(",")
    )
}

pub(super) fn assert_row_fit(view: &SettingsView, row_id: &str, ctx: &str) {
    let s = view.probe.bounds(&format!("{row_id}:show")).unwrap();
    let l = view.probe.bounds(&format!("{row_id}:label")).unwrap();
    let lm = view.probe.bounds(&format!("{row_id}:label:mask")).unwrap();
    assert!(
        l.size.width > px(0.) && l.right() <= lm.right() + px(0.5) && l.right() <= s.left(),
        "{ctx} {row_id}: label {l:?} must fit mask {lm:?} before Show {s:?}"
    );
    if let Some(d) = view.probe.bounds(&format!("{row_id}:disambig")) {
        let dm = view
            .probe
            .bounds(&format!("{row_id}:disambig:mask"))
            .unwrap();
        let below = d.top() >= s.bottom() - px(0.5);
        assert!(
            d.size.width > px(0.)
                && d.left() >= dm.left()
                && d.right() <= dm.right() + px(0.5)
                && (below || d.right() <= s.left()),
            "{ctx} {row_id}: caption {d:?} must fit mask {dm:?} without overlapping Show {s:?}"
        );
    }
}

pub(super) fn rows_differ_visually(
    view: &SettingsView,
    img: &image::RgbaImage,
    scale: f32,
    a: &str,
    b: &str,
) -> bool {
    let la = view.probe.clipped(&format!("{a}:label")).unwrap();
    let lb = view.probe.clipped(&format!("{b}:label")).unwrap();
    if boxes_differ_in_ink(img, la, lb, scale) > 0 {
        return true;
    }
    match (
        view.probe.clipped(&format!("{a}:disambig")),
        view.probe.clipped(&format!("{b}:disambig")),
    ) {
        (Some(da), Some(db)) => boxes_differ_in_ink(img, da, db, scale) > 0,
        (None, None) => false,
        _ => true,
    }
}

pub(super) fn open_headless_settings(
    app: &mut gpui::TestAppContext,
    places: &str,
    query: Option<&str>,
    scroll_last: Option<&str>,
) -> gpui::WindowHandle<SettingsView> {
    let doc = flea::jsondoc::parse(&format!(r#"{{"places":{places}}}"#)).unwrap();
    let store = Box::new(crate::window::settings::SessionStore {
        document: doc,
        patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    });
    let window = crate::test_window::open_headless(app, size(px(560.), px(720.)), |window, cx| {
        window.set_scale_factor(1.);
        let mut panel = Panel::new(
            store,
            crate::g2::settings_pages::Facts::default(),
            Arc::new(crate::test_catalogs::english()),
        );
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
        if let Some(last_id) = scroll_last {
            window
                .update(app, |view, _, _| {
                    let idx = view
                        .panel
                        .rows
                        .iter()
                        .position(|r| r.id == last_id)
                        .unwrap();
                    view.panel.cursor = idx;
                    view.panel.reveal();
                })
                .unwrap();
        }
        app.update_window(window.into(), |_, window, cx| {
            window.activate_window();
            window.refresh();
            window.draw(cx);
        })
        .unwrap();
    }
    window
}

fn assert_pairwise_visual_distinct(
    app: &mut gpui::TestAppContext,
    places: &str,
    query: Option<&str>,
    row_ids: &[String],
    ctx: &str,
) {
    let last = if query.is_none() {
        row_ids.last().map(String::as_str)
    } else {
        None
    };
    let window = open_headless_settings(app, places, query, last);
    let img = crate::test_window::capture(app, window.into()).unwrap();
    let scale = img.width() as f32 / 560.;
    window
        .update(app, |view, _, _| {
            for id in row_ids {
                assert_row_fit(view, id, ctx);
            }
            for i in 0..row_ids.len() {
                for j in (i + 1)..row_ids.len() {
                    assert!(
                        rows_differ_visually(view, &img, scale, &row_ids[i], &row_ids[j]),
                        "{ctx}: {} and {} must differ visually on equal unfocused ground",
                        row_ids[i],
                        row_ids[j]
                    );
                }
            }
        })
        .unwrap();
}

pub(super) struct TieCase {
    pub(super) name: &'static str,
    pub(super) query: &'static str,
    pub(super) search_keys: &'static str,
    pub(super) anchor: (&'static str, &'static str),
    pub(super) entries: &'static [(&'static str, &'static str)],
    pub(super) remove_idx: usize,
}

pub(super) const TIE_CASES: &[TieCase] = &[
    TieCase {
        name: "3-way-captionless",
        query: "Volume 01",
        search_keys: "/ V o l u m e space 0 1",
        anchor: (
            "partuuid:00000000-0000-0000-0000-0000000000a1",
            "Anchor Volume 01",
        ),
        entries: &[
            (
                "partuuid:11111111-2222-3333-4444-555566660101",
                "Thunderbolt NVMe Studio Archive Project 1 Volume 01",
            ),
            (
                "partuuid:11111111-2222-3333-4444-555566660102",
                "Thunderbolt NVMe Studio Archive Project 2 Volume 01",
            ),
            (
                "partuuid:11111111-2222-3333-4444-555566660103",
                "Thunderbolt NVMe Studio Backups Project 1 Volume 01",
            ),
        ],
        remove_idx: 1,
    },
    TieCase {
        name: "4-way-captioned",
        query: "Archive",
        search_keys: "/ A r c h i v e",
        anchor: (
            "partuuid:00000000-0000-0000-0000-0000000000a2",
            "Archive Anchor",
        ),
        entries: &[
            (
                "device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool1-vol-01",
                "Archive",
            ),
            (
                "device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool2-vol-01",
                "Archive",
            ),
            (
                "device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool1-vol-02",
                "Archive",
            ),
            (
                "device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool2-vol-02",
                "Archive",
            ),
        ],
        remove_idx: 3,
    },
    TieCase {
        name: "4-way-captionless",
        query: "Thunderbolt",
        search_keys: "/ T h u n d e r b o l t",
        anchor: (
            "partuuid:00000000-0000-0000-0000-0000000000a3",
            "Thunderbolt Anchor",
        ),
        entries: &[
            (
                "partuuid:11111111-2222-3333-4444-555566660201",
                "Thunderbolt NVMe Studio Archive Volume 01",
            ),
            (
                "partuuid:11111111-2222-3333-4444-555566660202",
                "Thunderbolt NVMe Studio Archive Volume 02",
            ),
            (
                "partuuid:11111111-2222-3333-4444-555566660203",
                "Thunderbolt NVMe Studio Backups Volume 01",
            ),
            (
                "partuuid:11111111-2222-3333-4444-555566660204",
                "Thunderbolt NVMe Studio Backups Volume 02",
            ),
        ],
        remove_idx: 3,
    },
];

#[test]
fn narrow_560_t20_three_and_four_way_ties_distinct_before_and_after_sibling_removal() {
    let theme = tokyo_theme();
    let mut app = crate::test_window::headless();
    app.update(|cx| {
        cx.set_global(theme);
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });

    for case in TIE_CASES {
        let all_row_ids: Vec<String> = case
            .entries
            .iter()
            .map(|(id, _)| format!("hiddenDevice:{id}"))
            .collect();
        let places_full = make_places_json(case.entries);
        let mut search_entries = vec![case.anchor];
        search_entries.extend_from_slice(case.entries);
        let search_full = make_places_json(&search_entries);

        // Full group distinct in Places and Search on equal unfocused grounds.
        assert_pairwise_visual_distinct(
            &mut app,
            &places_full,
            None,
            &all_row_ids,
            &format!("{} places full", case.name),
        );
        assert_pairwise_visual_distinct(
            &mut app,
            &search_full,
            Some(case.query),
            &all_row_ids,
            &format!("{} search full", case.name),
        );

        // After removing one sibling, remaining siblings stay pairwise distinct in both views.
        let rem_entries: Vec<(&str, &str)> = case
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, &e)| (i != case.remove_idx).then_some(e))
            .collect();
        let rem_row_ids: Vec<String> = rem_entries
            .iter()
            .map(|(id, _)| format!("hiddenDevice:{id}"))
            .collect();
        let places_rem = make_places_json(&rem_entries);
        let mut search_rem_entries = vec![case.anchor];
        search_rem_entries.extend_from_slice(&rem_entries);
        let search_rem = make_places_json(&search_rem_entries);
        assert_pairwise_visual_distinct(
            &mut app,
            &places_rem,
            None,
            &rem_row_ids,
            &format!("{} places after-remove", case.name),
        );
        assert_pairwise_visual_distinct(
            &mut app,
            &search_rem,
            Some(case.query),
            &rem_row_ids,
            &format!("{} search after-remove", case.name),
        );
    }
}

#[gpui::test]
fn narrow_560_t20_three_and_four_way_ties_expose_distinct_a11y_and_restore_exact_ids(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    for case in TIE_CASES {
        let places = make_places_json(case.entries);
        let target_id = case.entries[case.remove_idx].0;
        let target_row = format!("hiddenDevice:{target_id}");

        for in_search in [false, true] {
            let (shell, _service, mut vcx) = root_with(cx, &places, MULTI_DRIVE);
            vcx.simulate_accessibility_activation();
            vcx.simulate_resize(size(px(560.), px(720.)));
            open_places_settings(&shell, &mut vcx);
            vcx.update(|_, cx| {
                let panel = shell.read(cx).settings.panel.clone().unwrap();
                panel.update(cx, |view, cx| {
                    view.typeface = bench::bench_typeface().at_base(20);
                    if !in_search {
                        let idx = view
                            .panel
                            .rows
                            .iter()
                            .position(|r| r.id == target_row)
                            .unwrap();
                        view.panel.cursor = idx;
                        view.panel.reveal();
                    }
                    cx.notify();
                });
            });
            native_frames(&mut vcx);
            if in_search {
                vcx.simulate_keystrokes(case.search_keys);
                native_frames(&mut vcx);
            }
            let show_buttons: Vec<String> = a11y_buttons(&mut vcx)
                .into_iter()
                .filter(|b| b.starts_with("Show ("))
                .collect();
            let unique: std::collections::HashSet<&str> =
                show_buttons.iter().map(String::as_str).collect();
            assert_eq!(
                unique.len(),
                case.entries.len(),
                "{} (search={in_search}): distinct Show a11y names required, got {show_buttons:?}",
                case.name
            );
            let pt = shell.read_with(&vcx, |shell, cx| {
                let view = shell.settings.panel.as_ref().unwrap().read(cx);
                assert_row_fit(view, &target_row, case.name);
                view.probe
                    .bounds(&format!("{target_row}:show"))
                    .unwrap()
                    .center()
            });
            vcx.simulate_click(pt, Modifiers::none());
            native_frames(&mut vcx);
            let after = hidden_ids(&shell, &vcx);
            assert_eq!(after.len(), case.entries.len() - 1);
            assert!(!after.iter().any(|id| id == target_id));
            for (i, (id, _)) in case.entries.iter().enumerate() {
                if i != case.remove_idx {
                    assert!(after.iter().any(|kept| kept == id));
                }
            }
            shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
        }
    }
}
