//! Narrow 560 px text-14 and text-20 sibling-collision counterexample tests on equal unfocused grounds.
use super::narrow_tests::{a11y_buttons, boxes_differ_in_ink, hidden_ids, tokyo_theme};
use super::*;
use crate::g2::settings_pages::{Panel, SettingsView};
use crate::list::bench;
use gpui::{px, size, Modifiers};
use std::borrow::Cow;

const APPLE_A: &str = "hiddenDevice:device:/dev/nvme0n1p4";
const APPLE_B: &str = "hiddenDevice:device:/dev/nvme1n1p4";
const POOL_A: &str =
    "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool1-vol-01";
const POOL_B: &str =
    "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool2-vol-01";
const MID_A: &str = "hiddenDevice:partuuid:11111111-2222-3333-4444-555566660011";
const MID_B: &str = "hiddenDevice:partuuid:11111111-2222-3333-4444-555566660012";

const COUNTEREXAMPLES_PLACES: &str = concat!(
    r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
    r#"{"id":"device:/dev/nvme0n1p4","label":"APPLE SSD AP1024Z"},"#,
    r#"{"id":"device:/dev/nvme1n1p4","label":"APPLE SSD AP1024Z"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool1-vol-01","label":"Archive"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool2-vol-01","label":"Archive"},"#,
    r#"{"id":"partuuid:11111111-2222-3333-4444-555566660011","label":"Thunderbolt NVMe Studio Archive Volume 01"},"#,
    r#"{"id":"partuuid:11111111-2222-3333-4444-555566660012","label":"Thunderbolt NVMe Studio Backups Volume 01"}"#,
    r#"]}"#,
);

// Leading decoy hits keep both target siblings unfocused on identical ground during search.
const COUNTEREXAMPLES_SEARCH: &str = concat!(
    r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
    r#"{"id":"partuuid:00000000-0000-0000-0000-000000000001","label":"APPLE Anchor"},"#,
    r#"{"id":"device:/dev/nvme0n1p4","label":"APPLE SSD AP1024Z"},"#,
    r#"{"id":"device:/dev/nvme1n1p4","label":"APPLE SSD AP1024Z"},"#,
    r#"{"id":"partuuid:00000000-0000-0000-0000-000000000002","label":"Archive Anchor"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool1-vol-01","label":"Archive"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool2-vol-01","label":"Archive"},"#,
    r#"{"id":"partuuid:00000000-0000-0000-0000-000000000003","label":"Anchor Volume 01"},"#,
    r#"{"id":"partuuid:11111111-2222-3333-4444-555566660011","label":"Thunderbolt NVMe Studio Archive Volume 01"},"#,
    r#"{"id":"partuuid:11111111-2222-3333-4444-555566660012","label":"Thunderbolt NVMe Studio Backups Volume 01"}"#,
    r#"]}"#,
);

fn assert_row_clips(view: &SettingsView, id: &str, captioned: bool, ctx: &str) {
    let s = view.probe.bounds(&format!("{id}:show")).unwrap();
    let l = view.probe.bounds(&format!("{id}:label")).unwrap();
    let lm = view.probe.bounds(&format!("{id}:label:mask")).unwrap();
    assert!(
        l.size.width > px(0.) && l.right() <= lm.right() + px(0.5) && l.right() <= s.left(),
        "{ctx} {id}: label {l:?} must fit mask {lm:?} before Show {s:?}"
    );
    if captioned {
        let d = view.probe.bounds(&format!("{id}:disambig")).unwrap();
        let dm = view.probe.bounds(&format!("{id}:disambig:mask")).unwrap();
        let below_show = d.top() >= s.bottom() - px(0.5);
        assert!(
            d.size.width > px(0.)
                && d.left() >= dm.left()
                && d.right() <= dm.right() + px(0.5)
                && (below_show || d.right() <= s.left()),
            "{ctx} {id}: caption {d:?} must fit mask {dm:?} without colliding Show {s:?}"
        );
    }
}

#[test]
fn narrow_560_three_sibling_counterexamples_distinct_on_equal_unfocused_grounds() {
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

    for text_size in [14u32, 20u32] {
        // 1. Places pane: all 6 rows unfocused (Side::Rail), scroll to reveal all 6.
        let doc =
            flea::jsondoc::parse(&format!(r#"{{"places":{COUNTEREXAMPLES_PLACES}}}"#)).unwrap();
        let store = Box::new(crate::window::settings::SessionStore {
            document: doc,
            patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
        });
        let window =
            crate::test_window::open_headless(&app, size(px(560.), px(720.)), |window, cx| {
                window.set_scale_factor(1.);
                let mut panel = Panel::new(
                    store,
                    crate::g2::settings_pages::Facts::default(),
                    Arc::new(crate::test_catalogs::english()),
                );
                panel.show_section("places");
                cx.new(|cx| {
                    let mut view = SettingsView::new(panel, cx);
                    view.typeface = bench::bench_typeface().at_base(text_size);
                    view.panel.side = crate::g2::settings_pages::panel::Side::Rail;
                    window.focus(&view.focus, cx);
                    view
                })
            })
            .unwrap();

        for (pair_name, a_id, b_id, probe_suffix, captioned) in [
            ("apple-nvme", APPLE_A, APPLE_B, "disambig", true),
            ("archive-pool", POOL_A, POOL_B, "disambig", true),
            ("middle-word", MID_A, MID_B, "label", false),
        ] {
            for _ in 0..3 {
                app.run_until_parked();
                window
                    .update(&mut app, |view, _, _| {
                        let target = view.panel.rows.iter().position(|r| r.id == b_id).unwrap();
                        view.panel.cursor = target;
                        view.panel.reveal();
                    })
                    .unwrap();
                app.update_window(window.into(), |_, window, cx| {
                    window.activate_window();
                    window.refresh();
                    window.draw(cx);
                })
                .unwrap();
            }
            let img = crate::test_window::capture(&mut app, window.into()).unwrap();
            let scale = img.width() as f32 / 560.;
            window
                .update(&mut app, |view, _, _| {
                    let ctx = format!("places t{text_size} {pair_name}");
                    assert_row_clips(view, a_id, captioned, &ctx);
                    assert_row_clips(view, b_id, captioned, &ctx);
                    let ba = view.probe.clipped(&format!("{a_id}:{probe_suffix}")).unwrap();
                    let bb = view.probe.clipped(&format!("{b_id}:{probe_suffix}")).unwrap();
                    assert!(
                        boxes_differ_in_ink(&img, ba, bb, scale) > 0,
                        "{ctx}: siblings must have distinct visible pixels on equal unfocused ground"
                    );
                })
                .unwrap();
        }

        // 2. Settings search: decoy hit 0 stays lifted; both siblings sit on equal unfocused ground.
        for (pair_name, query, a_id, b_id, probe_suffix, captioned) in [
            ("apple-nvme", "APPLE", APPLE_A, APPLE_B, "disambig", true),
            ("archive-pool", "Archive", POOL_A, POOL_B, "disambig", true),
            ("middle-word", "Volume 01", MID_A, MID_B, "label", false),
        ] {
            let doc =
                flea::jsondoc::parse(&format!(r#"{{"places":{COUNTEREXAMPLES_SEARCH}}}"#)).unwrap();
            let store = Box::new(crate::window::settings::SessionStore {
                document: doc,
                patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            });
            let sw =
                crate::test_window::open_headless(&app, size(px(560.), px(720.)), |window, cx| {
                    window.set_scale_factor(1.);
                    let mut panel = Panel::new(
                        store,
                        crate::g2::settings_pages::Facts::default(),
                        Arc::new(crate::test_catalogs::english()),
                    );
                    panel.show_section("places");
                    cx.new(|cx| {
                        let mut view = SettingsView::new(panel, cx);
                        view.typeface = bench::bench_typeface().at_base(text_size);
                        view.panel.key("/", "/", false);
                        for ch in query.chars() {
                            let s = ch.to_string();
                            view.panel.key(&s, &s, false);
                        }
                        window.focus(&view.focus, cx);
                        view
                    })
                })
                .unwrap();
            for _ in 0..3 {
                app.run_until_parked();
                app.update_window(sw.into(), |_, window, cx| {
                    window.activate_window();
                    window.refresh();
                    window.draw(cx);
                })
                .unwrap();
            }
            let img = crate::test_window::capture(&mut app, sw.into()).unwrap();
            let scale = img.width() as f32 / 560.;
            sw.update(&mut app, |view, _, _| {
                let ctx = format!("search t{text_size} {pair_name}");
                assert_row_clips(view, a_id, captioned, &ctx);
                assert_row_clips(view, b_id, captioned, &ctx);
                let ba = view.probe.clipped(&format!("{a_id}:{probe_suffix}")).unwrap();
                let bb = view.probe.clipped(&format!("{b_id}:{probe_suffix}")).unwrap();
                assert!(
                    boxes_differ_in_ink(&img, ba, bb, scale) > 0,
                    "{ctx}: search siblings must have distinct visible pixels on equal unfocused ground"
                );
            })
            .unwrap();
        }
    }
}

#[gpui::test]
fn narrow_560_three_counterexamples_expose_distinct_a11y_and_restore_exact_ids(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    for text_size in [14u32, 20u32] {
        // Places: verify all 6 accessible names and exact restore of nvme1n1p4.
        let (shell, _service, mut vcx) = root_with(cx, COUNTEREXAMPLES_PLACES, MULTI_DRIVE);
        vcx.simulate_accessibility_activation();
        vcx.simulate_resize(size(px(560.), px(720.)));
        open_places_settings(&shell, &mut vcx);
        vcx.update(|_, cx| {
            let panel = shell.read(cx).settings.panel.clone().unwrap();
            panel.update(cx, |view, cx| {
                view.typeface = bench::bench_typeface().at_base(text_size);
                let last = view.panel.rows.iter().position(|r| r.id == MID_B).unwrap();
                view.panel.cursor = last;
                view.panel.reveal();
                cx.notify();
            });
        });
        native_frames(&mut vcx);
        let buttons = a11y_buttons(&mut vcx);
        for expected in [
            "Show (APPLE SSD AP1024Z, nvme0n1p4)",
            "Show (APPLE SSD AP1024Z, nvme1n1p4)",
            "Show (Thunderbolt NVMe Studio Archive Volume 01)",
            "Show (Thunderbolt NVMe Studio Backups Volume 01)",
        ] {
            assert!(
                buttons.iter().any(|b| b == expected),
                "places t{text_size} missing {expected:?} in {buttons:?}"
            );
        }
        assert!(buttons.iter().any(|b| b.contains("pool1-vol-01")));
        assert!(buttons.iter().any(|b| b.contains("pool2-vol-01")));
        assert!(buttons.iter().all(|b| !b.contains("...")));

        // Scroll to APPLE_B and restore exact ID.
        vcx.update(|_, cx| {
            let panel = shell.read(cx).settings.panel.clone().unwrap();
            panel.update(cx, |view, cx| {
                let idx = view
                    .panel
                    .rows
                    .iter()
                    .position(|r| r.id == APPLE_B)
                    .unwrap();
                view.panel.cursor = idx;
                view.panel.reveal();
                cx.notify();
            });
        });
        native_frames(&mut vcx);
        let pt = shell.read_with(&vcx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_row_clips(view, APPLE_B, true, &format!("places-click t{text_size}"));
            view.probe
                .bounds(&format!("{APPLE_B}:show"))
                .unwrap()
                .center()
        });
        vcx.simulate_click(pt, Modifiers::none());
        native_frames(&mut vcx);
        let after = hidden_ids(&shell, &vcx);
        assert!(after.contains(&"device:/dev/nvme0n1p4".into()));
        assert!(!after.contains(&"device:/dev/nvme1n1p4".into()));
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());

        // Settings search: restore exact pool2-vol-01 and Backups Volume 01.
        for (query, target_row, kept_id, removed_id) in [
            (
                "/ A r c h i v e",
                POOL_B,
                "device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool1-vol-01",
                "device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool2-vol-01",
            ),
            (
                "/ V o l u m e space 0 1",
                MID_B,
                "partuuid:11111111-2222-3333-4444-555566660011",
                "partuuid:11111111-2222-3333-4444-555566660012",
            ),
        ] {
            let (shell, _service, mut scx) = root_with(cx, COUNTEREXAMPLES_PLACES, MULTI_DRIVE);
            scx.simulate_accessibility_activation();
            scx.simulate_resize(size(px(560.), px(720.)));
            open_places_settings(&shell, &mut scx);
            scx.update(|_, cx| {
                let panel = shell.read(cx).settings.panel.clone().unwrap();
                panel.update(cx, |view, cx| {
                    view.typeface = bench::bench_typeface().at_base(text_size);
                    cx.notify();
                });
            });
            native_frames(&mut scx);
            scx.simulate_keystrokes(query);
            native_frames(&mut scx);
            let pt = shell.read_with(&scx, |shell, cx| {
                let view = shell.settings.panel.as_ref().unwrap().read(cx);
                assert_row_clips(view, target_row, target_row == POOL_B, "search-click");
                view.probe
                    .bounds(&format!("{target_row}:show"))
                    .unwrap()
                    .center()
            });
            scx.simulate_click(pt, Modifiers::none());
            native_frames(&mut scx);
            let after = hidden_ids(&shell, &scx);
            assert!(after.contains(&kept_id.into()));
            assert!(!after.contains(&removed_id.into()));
            shell.update(&mut scx, |shell, _| shell.stop_for_app_quit());
        }
    }
}
