//! Narrow 560 px text-14 and text-20 measured-width caption fit, middle-elided long names, and visible ink tests.
use super::*;
use crate::g2::settings_pages::{Panel, SettingsView};
use crate::list::bench;
use crate::palette::Theme;
use flea::jsondoc::Json;
use gpui::{px, size, Bounds, Modifiers, Pixels};
use std::borrow::Cow;

const NARROW_FOUR_HIDDEN: &str = concat!(
    r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
    r#"{"id":"partuuid:11111111-2222-3333-4444-555566660001","label":"Thunderbolt NVMe Studio Archive Volume 01"},"#,
    r#"{"id":"partuuid:11111111-2222-3333-4444-555566660002","label":"Thunderbolt NVMe Studio Archive Volume 02"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01","label":"Archive"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02","label":"Archive"}"#,
    r#"]}"#,
);

const VOL_01: &str = "hiddenDevice:partuuid:11111111-2222-3333-4444-555566660001";
const VOL_02: &str = "hiddenDevice:partuuid:11111111-2222-3333-4444-555566660002";
const ARCH_01: &str =
    "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01";
const ARCH_02: &str =
    "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02";

pub(super) fn hidden_ids(shell: &Entity<Shell>, cx: &VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        flea::ui_logic_device_rail::hidden::hidden_devices(&shell.launch.settings.data)
            .into_iter()
            .map(|d| d.id)
            .collect()
    })
}

pub(super) fn a11y_buttons(cx: &mut VisualTestContext) -> Vec<String> {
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

pub(super) fn boxes_differ_in_ink(
    image: &image::RgbaImage,
    a: Bounds<Pixels>,
    b: Bounds<Pixels>,
    scale: f32,
) -> usize {
    let sample = |bounds: Bounds<Pixels>| {
        let x0 = (f32::from(bounds.left()) * scale).floor().max(0.) as u32;
        let y0 = (f32::from(bounds.top()) * scale).floor().max(0.) as u32;
        let x1 = (f32::from(bounds.right()) * scale)
            .ceil()
            .min(image.width() as f32) as u32;
        let y1 = (f32::from(bounds.bottom()) * scale)
            .ceil()
            .min(image.height() as f32) as u32;
        let mut out = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let [r, g, b, _] = image.get_pixel(x, y).0;
                out.push([r, g, b]);
            }
        }
        out
    };
    let (sa, sb) = (sample(a), sample(b));
    let mut diffs = sa.len().abs_diff(sb.len());
    for ([ar, ag, ab], [br, bg, bb]) in sa.into_iter().zip(sb) {
        if ar.abs_diff(br) > 8 || ag.abs_diff(bg) > 8 || ab.abs_diff(bb) > 8 {
            diffs += 1;
        }
    }
    diffs
}

fn assert_caption_and_label_clips(view: &SettingsView, ctx: &str) {
    for id in [ARCH_01, ARCH_02] {
        let d = view.probe.bounds(&format!("{id}:disambig")).unwrap();
        let m = view.probe.bounds(&format!("{id}:disambig:mask")).unwrap();
        let s = view.probe.bounds(&format!("{id}:show")).unwrap();
        assert!(
            d.size.width > px(0.)
                && d.left() >= m.left()
                && d.right() <= m.right() + px(0.5)
                && d.right() <= s.left(),
            "{ctx} {id}: caption {d:?} must fit inside mask {m:?} before Show {s:?}"
        );
    }
    for id in [VOL_01, VOL_02] {
        let l = view.probe.bounds(&format!("{id}:label")).unwrap();
        let m = view.probe.bounds(&format!("{id}:label:mask")).unwrap();
        let s = view.probe.bounds(&format!("{id}:show")).unwrap();
        assert!(
            l.size.width > px(0.) && l.right() <= m.right() + px(0.5) && l.right() <= s.left(),
            "{ctx} {id}: label {l:?} must fit inside mask {m:?} before Show {s:?}"
        );
    }
}

fn assert_four_a11y_names(buttons: &[String], ctx: &str) {
    let has = |pred: fn(&str) -> bool| buttons.iter().any(|b| pred(b));
    assert!(
        has(|b| b == "Show (Thunderbolt NVMe Studio Archive Volume 01)"),
        "{ctx}: missing Vol 01: {buttons:?}"
    );
    assert!(
        has(|b| b == "Show (Thunderbolt NVMe Studio Archive Volume 02)"),
        "{ctx}: missing Vol 02: {buttons:?}"
    );
    assert!(
        has(|b| b.starts_with("Show (Archive, \u{2026}") && b.ends_with("01)")),
        "{ctx}: missing Archive 01: {buttons:?}"
    );
    assert!(
        has(|b| b.starts_with("Show (Archive, \u{2026}") && b.ends_with("02)")),
        "{ctx}: missing Archive 02: {buttons:?}"
    );
    assert!(
        buttons.iter().all(|b| !b.contains("...")),
        "{ctx}: ASCII triple dots forbidden: {buttons:?}"
    );
}

pub(super) fn tokyo_theme() -> Theme {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    Theme::from_text(
        fixture
            .get("palettes")
            .unwrap()
            .get("tokyo-night")
            .unwrap()
            .as_str()
            .unwrap(),
    )
}

#[test]
fn narrow_560_text_14_and_20_keep_captions_inside_clip_and_distinct_visible_ink() {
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
        for searching in [false, true] {
            let doc =
                flea::jsondoc::parse(&format!(r#"{{"places":{NARROW_FOUR_HIDDEN}}}"#)).unwrap();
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
                        if searching {
                            view.panel.key("/", "/", false);
                            for ch in "Archive".chars() {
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
                if !searching {
                    window
                        .update(&mut app, |view, _, _| {
                            let last = view
                                .panel
                                .rows
                                .iter()
                                .position(|r| r.id == ARCH_02)
                                .unwrap();
                            view.panel.cursor = last;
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
            let image = crate::test_window::capture(&mut app, window.into()).unwrap();
            let scale = image.width() as f32 / 560.;
            let mode = if searching { "search" } else { "places" };

            window
                .update(&mut app, |view, _, _| {
                    assert_caption_and_label_clips(view, &format!("t{text_size} {mode}"));
                    let a1 = view.probe.clipped(&format!("{ARCH_01}:disambig")).unwrap();
                    let a2 = view.probe.clipped(&format!("{ARCH_02}:disambig")).unwrap();
                    assert!(
                        boxes_differ_in_ink(&image, a1, a2, scale) > 0,
                        "t{text_size} {mode}: Archive captions must have distinct visible ink"
                    );
                    if !searching {
                        let v1 = view.probe.clipped(&format!("{VOL_01}:label")).unwrap();
                        let v2 = view.probe.clipped(&format!("{VOL_02}:label")).unwrap();
                        assert!(
                            boxes_differ_in_ink(&image, v1, v2, scale) > 0,
                            "t{text_size} places: Volume labels must have distinct visible ink"
                        );
                    } else {
                        view.panel.key("down", "", false);
                        view.panel.key("down", "", false);
                    }
                })
                .unwrap();

            if searching {
                for _ in 0..2 {
                    app.run_until_parked();
                    app.update_window(window.into(), |_, window, cx| {
                        window.activate_window();
                        window.refresh();
                        window.draw(cx);
                    })
                    .unwrap();
                }
                let image2 = crate::test_window::capture(&mut app, window.into()).unwrap();
                window
                    .update(&mut app, |view, _, _| {
                        let v1 = view.probe.clipped(&format!("{VOL_01}:label")).unwrap();
                        let v2 = view.probe.clipped(&format!("{VOL_02}:label")).unwrap();
                        assert!(
                            boxes_differ_in_ink(&image2, v1, v2, scale) > 0,
                            "t{text_size} search: Volume labels must have distinct visible ink"
                        );
                    })
                    .unwrap();
            }
        }
    }
}

#[gpui::test]
fn narrow_560_text_14_and_20_places_and_search_expose_all_four_a11y_names_and_restore_exact_id(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    for text_size in [14u32, 20u32] {
        // 1. Places at 560 px: verify all 4 accessible names, clip bounds, and exact Archive 02 restore.
        let (shell, _service, mut vcx) = root_with(cx, NARROW_FOUR_HIDDEN, MULTI_DRIVE);
        vcx.simulate_accessibility_activation();
        vcx.simulate_resize(size(px(560.), px(720.)));
        open_places_settings(&shell, &mut vcx);
        vcx.update(|_, cx| {
            let panel = shell.read(cx).settings.panel.clone().unwrap();
            panel.update(cx, |view, cx| {
                view.typeface = bench::bench_typeface().at_base(text_size);
                let last = view
                    .panel
                    .rows
                    .iter()
                    .position(|r| r.id == ARCH_02)
                    .unwrap();
                view.panel.cursor = last;
                view.panel.reveal();
                cx.notify();
            });
        });
        native_frames(&mut vcx);
        assert_four_a11y_names(&a11y_buttons(&mut vcx), &format!("places t{text_size}"));

        let show_arch02 = shell.read_with(&vcx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_caption_and_label_clips(view, &format!("places-a11y t{text_size}"));
            view.probe
                .bounds(&format!("{ARCH_02}:show"))
                .unwrap()
                .center()
        });
        vcx.simulate_click(show_arch02, Modifiers::none());
        native_frames(&mut vcx);
        let after_places = hidden_ids(&shell, &vcx);
        assert_eq!(after_places.len(), 3);
        assert!(after_places.contains(
            &"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01".into()
        ));
        assert!(!after_places.contains(
            &"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02".into()
        ));
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());

        // 2. Settings search at 560 px: verify all 4 accessible names, clip bounds, and exact Volume 02 restore.
        let (shell, _service, mut scx) = root_with(cx, NARROW_FOUR_HIDDEN, MULTI_DRIVE);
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
        scx.simulate_keystrokes("/ A r c h i v e");
        native_frames(&mut scx);
        assert_four_a11y_names(&a11y_buttons(&mut scx), &format!("search t{text_size}"));

        let show_vol02 = shell.read_with(&scx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_caption_and_label_clips(view, &format!("search-a11y t{text_size}"));
            view.probe
                .bounds(&format!("{VOL_02}:show"))
                .unwrap()
                .center()
        });
        scx.simulate_click(show_vol02, Modifiers::none());
        native_frames(&mut scx);
        let after_search = hidden_ids(&shell, &scx);
        assert_eq!(after_search.len(), 3);
        assert!(after_search.contains(&"partuuid:11111111-2222-3333-4444-555566660001".into()));
        assert!(!after_search.contains(&"partuuid:11111111-2222-3333-4444-555566660002".into()));
        shell.update(&mut scx, |shell, _| shell.stop_for_app_quit());
    }
}
