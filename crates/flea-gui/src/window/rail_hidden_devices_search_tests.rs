//! Narrow 560 px duplicate disambiguation and search-result Show focus paint regressions.
use super::*;
use flea::jsondoc::Json;
use flea::theme::{ratio, Color};
use gpui::{px, size, Modifiers};

fn hidden_ids(shell: &Entity<Shell>, cx: &VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        flea::ui_logic_device_rail::hidden::hidden_devices(&shell.launch.settings.data)
            .into_iter()
            .map(|d| d.id)
            .collect()
    })
}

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

#[gpui::test]
fn narrow_560_namespace_and_long_mapper_duplicates_stay_visible_accessible_and_restorable(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = concat!(
        r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
        r#"{"id":"partuuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
        r#"{"id":"uuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
        r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01","label":"Backup"},"#,
        r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02","label":"Backup"}"#,
        r#"]}"#,
    );
    let (shell, _service, mut cx) = root_with(cx, places, MULTI_DRIVE);
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(560.), px(720.)));
    open_places_settings(&shell, &mut cx);

    let row_ids = [
        "hiddenDevice:partuuid:01234567-89ab-cdef-0123-456789abcdef",
        "hiddenDevice:uuid:01234567-89ab-cdef-0123-456789abcdef",
        "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01",
        "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02",
    ];
    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        for id in row_ids {
            let disambig = view
                .probe
                .bounds(&format!("{id}:disambig"))
                .expect("disambig bounds at 560 px");
            let show = view
                .probe
                .bounds(&format!("{id}:show"))
                .expect("show bounds at 560 px");
            assert!(
                disambig.size.width > px(0.) && disambig.right() <= show.left(),
                "{id}: disambiguator {disambig:?} must fit cleanly before Show {show:?}"
            );
        }
    });

    let places_buttons = a11y_buttons(&mut cx);
    assert!(places_buttons
        .iter()
        .any(|b| b == "Show (Backup, partuuid:89abcdef)"));
    assert!(places_buttons
        .iter()
        .any(|b| b == "Show (Backup, uuid:89abcdef)"));
    assert!(places_buttons
        .iter()
        .any(|b| b.starts_with("Show (Backup, device:\u{2026}") && b.ends_with("01)")));
    assert!(places_buttons
        .iter()
        .any(|b| b.starts_with("Show (Backup, device:\u{2026}") && b.ends_with("02)")));
    assert!(
        places_buttons.iter().all(|b| !b.contains("...")),
        "accessible labels must use U+2026, never ASCII triple dots: {places_buttons:?}"
    );

    // Search for Backup at 560 px: verify all 4 distinct accessible Show buttons and exact record restoration.
    cx.simulate_keystrokes("/ B a c k u p");
    native_frames(&mut cx);
    let search_buttons = a11y_buttons(&mut cx);
    assert!(search_buttons
        .iter()
        .any(|b| b == "Show (Backup, partuuid:89abcdef)"));
    assert!(search_buttons
        .iter()
        .any(|b| b == "Show (Backup, uuid:89abcdef)"));
    assert!(search_buttons
        .iter()
        .any(|b| b.starts_with("Show (Backup, device:\u{2026}") && b.ends_with("01)")));
    assert!(search_buttons
        .iter()
        .any(|b| b.starts_with("Show (Backup, device:\u{2026}") && b.ends_with("02)")));
    assert!(
        search_buttons.iter().all(|b| !b.contains("...")),
        "search accessible labels must use U+2026, never ASCII triple dots: {search_buttons:?}"
    );
    let show_uuid_pt = shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        for id in row_ids {
            let disambig = view.probe.bounds(&format!("{id}:disambig")).unwrap();
            let show = view.probe.bounds(&format!("{id}:show")).unwrap();
            assert!(disambig.right() <= show.left());
        }
        view.probe
            .bounds("hiddenDevice:uuid:01234567-89ab-cdef-0123-456789abcdef:show")
            .unwrap()
            .center()
    });
    cx.simulate_click(show_uuid_pt, Modifiers::none());
    native_frames(&mut cx);
    let remaining = hidden_ids(&shell, &cx);
    assert_eq!(remaining.len(), 3);
    assert!(remaining.contains(&"partuuid:01234567-89ab-cdef-0123-456789abcdef".into()));
    assert!(!remaining.contains(&"uuid:01234567-89ab-cdef-0123-456789abcdef".into()));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn sample_pixel(image: &image::RgbaImage, x: u32, y: u32) -> Color {
    let [r, g, b, _] = image.get_pixel(x, y).0.map(|v| f64::from(v) / 255.);
    Color::rgb(r, g, b)
}

#[test]
fn settings_search_show_paints_unfocused_washed_plate_and_requires_two_enters_to_restore() {
    use crate::g2::settings_pages::{seams::Ink, Panel, SettingsView};
    use crate::palette::{color, Theme};
    use flea::ui_logic_file_ops::card::ButtonState;

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    let mut app = crate::test_window::headless();

    for theme_name in ["tokyo-night", "catppuccin-latte"] {
        let theme = Theme::from_text(palettes.get(theme_name).unwrap().as_str().unwrap());
        app.update(|cx| cx.set_global(theme));
        let doc = flea::jsondoc::parse(
            r#"{"places":{"hiddenDevices":[{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"Backup"}]}}"#,
        )
        .unwrap();
        let patches = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let store = Box::new(crate::window::settings::SessionStore {
            document: doc,
            patches: patches.clone(),
        });
        let window =
            crate::test_window::open_headless(&app, size(px(900.), px(720.)), |window, cx| {
                window.set_scale_factor(1.);
                let panel = Panel::new(
                    store,
                    crate::g2::settings_pages::Facts::default(),
                    Arc::new(crate::test_catalogs::english()),
                );
                cx.new(|cx| {
                    let mut view = SettingsView::new(panel, cx);
                    view.panel.key("/", "/", false);
                    for ch in "Backup".chars() {
                        let s = ch.to_string();
                        view.panel.key(&s, &s, false);
                    }
                    window.focus(&view.focus, cx);
                    view
                })
            })
            .unwrap();
        for _ in 0..2 {
            app.run_until_parked();
            app.update_window(window.into(), |_, window, cx| {
                window.activate_window();
                window.refresh();
                window.draw(cx);
            })
            .unwrap();
        }
        let search_img = crate::test_window::capture(&mut app, window.into()).unwrap();

        let show_key = "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777:show";
        window
            .update(&mut app, |view, window, cx| {
                assert!(
                    view.panel.searching(),
                    "{theme_name}: search input owns focus"
                );
                let ink = Ink::inherited(&window.text_style(), theme);
                let bounds = view.probe.bounds(show_key).expect("search Show bounds");
                let scale = search_img.width() as f32 / 900.;
                let px_x = (f32::from(bounds.left() + px(3.)) * scale).ceil() as u32;
                let px_y = (f32::from(bounds.center().y) * scale).round() as u32;
                let painted = sample_pixel(&search_img, px_x, px_y);
                let washed = color(crate::controls::washed_secondary_paint(ink.controls).ground)
                    .quantized();
                let focused = color(
                    crate::controls::button_paint(
                        ink.controls,
                        ButtonState {
                            focused: true,
                            ..ButtonState::default()
                        },
                    )
                    .ground,
                )
                .quantized();
                let row_wash = color(ink.foreground.opacity(crate::controls::ROW_FOCUS))
                    .over(color(ink.surface))
                    .quantized();
                assert!(
                    ratio(painted, washed) < 1.03,
                    "{theme_name}: active={} img={:?} bounds={bounds:?} at=({px_x},{px_y}) painted={} washed={} focused={}",
                    window.is_window_active(),
                    search_img.dimensions(),
                    painted.hex(),
                    washed.hex(),
                    focused.hex()
                );
                assert!(
                    ratio(painted, focused) >= 1.18,
                    "{theme_name}: search Show must be distinct from focused plate"
                );
                assert!(
                    ratio(painted, row_wash) >= 1.15,
                    "{theme_name}: search Show must stand off the search result wash"
                );

                // First Enter opens Places without restoring Backup.
                view.panel.key("enter", "", false);
                assert!(!view.panel.searching());
                assert_eq!(view.panel.section, "places");
                assert!(
                    patches.borrow().is_empty(),
                    "{theme_name}: first Enter must open Places without restoring"
                );
                assert!(
                    view.panel
                        .rows
                        .iter()
                        .any(|r| r.kind == SettingsKind::HiddenDevice),
                    "{theme_name}: Backup row stays hidden after first Enter"
                );
                cx.notify();
            })
            .unwrap();
        for _ in 0..2 {
            app.run_until_parked();
            app.update_window(window.into(), |_, window, cx| {
                window.activate_window();
                window.refresh();
                window.draw(cx);
            })
            .unwrap();
        }
        let places_img = crate::test_window::capture(&mut app, window.into()).unwrap();

        window
            .update(&mut app, |view, window, cx| {
                let ink = Ink::inherited(&window.text_style(), theme);
                let bounds = view.probe.bounds(show_key).expect("Places Show bounds");
                let scale = places_img.width() as f32 / 900.;
                let px_x = (f32::from(bounds.left() + px(3.)) * scale).ceil() as u32;
                let px_y = (f32::from(bounds.center().y) * scale).round() as u32;
                let painted = sample_pixel(&places_img, px_x, px_y);
                let focused = color(
                    crate::controls::button_paint(
                        ink.controls,
                        ButtonState {
                            focused: true,
                            ..ButtonState::default()
                        },
                    )
                    .ground,
                )
                .quantized();
                assert!(
                    ratio(painted, focused) < 1.03,
                    "{theme_name}: Places focused Show must paint focused plate ({} vs {})",
                    painted.hex(),
                    focused.hex()
                );

                // Second Enter restores Backup.
                view.panel.key("enter", "", false);
                assert_eq!(
                    patches.borrow().len(),
                    1,
                    "{theme_name}: second Enter in Places must emit Show patch"
                );
                assert!(
                    !view
                        .panel
                        .rows
                        .iter()
                        .any(|r| r.kind == SettingsKind::HiddenDevice),
                    "{theme_name}: second Enter in Places must restore Backup"
                );
                cx.notify();
            })
            .unwrap();
    }
}
