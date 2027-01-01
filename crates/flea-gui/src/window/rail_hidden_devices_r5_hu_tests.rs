//! Hungarian shipped-catalog two-line Hidden Drives reflow tests at 560x720 text 20.
use super::narrow_tests::{a11y_buttons, boxes_differ_in_ink, hidden_ids, tokyo_theme};
use super::*;
use crate::g2::settings_pages::{Panel, SettingsView};
use crate::list::bench;
use gpui::{px, size, Modifiers};
use std::borrow::Cow;

const HU_FOUR_HIDDEN: &str = concat!(
    r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
    r#"{"id":"partuuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
    r#"{"id":"uuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01","label":"Archive"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02","label":"Archive"}"#,
    r#"]}"#,
);

const HU_SEARCH_WITH_ANCHORS: &str = concat!(
    r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":["#,
    r#"{"id":"partuuid:00000000-0000-0000-0000-000000000010","label":"Backup Anchor"},"#,
    r#"{"id":"partuuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
    r#"{"id":"uuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
    r#"{"id":"partuuid:00000000-0000-0000-0000-000000000011","label":"Archive Anchor"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01","label":"Archive"},"#,
    r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02","label":"Archive"}"#,
    r#"]}"#,
);

const BAK_P: &str = "hiddenDevice:partuuid:01234567-89ab-cdef-0123-456789abcdef";
const BAK_U: &str = "hiddenDevice:uuid:01234567-89ab-cdef-0123-456789abcdef";
const ARC_1: &str =
    "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01";
const ARC_2: &str =
    "hiddenDevice:device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02";

pub(super) const HU_DIR_MARKER: &str = ".flea-hu-test-owned";

pub(super) struct HuCatalogDir {
    path: std::path::PathBuf,
    token: String,
}

impl HuCatalogDir {
    pub(super) fn create_in(base: &std::path::Path, prefix: &str, start: u64) -> Self {
        for offset in 0..10_000u64 {
            let attempt = start.wrapping_add(offset);
            let path = base.join(format!("{prefix}-{attempt}"));
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    let token = format!("{}-{attempt}", std::process::id());
                    std::fs::write(path.join(HU_DIR_MARKER), &token).unwrap();
                    return Self { path, token };
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("failed to create exclusive temp dir {path:?}: {e}"),
            }
        }
        panic!("exhausted exclusive temp dir attempts in {base:?} for {prefix}");
    }

    pub(super) fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for HuCatalogDir {
    fn drop(&mut self) {
        let marker = self.path.join(HU_DIR_MARKER);
        if std::fs::read_to_string(&marker).ok().as_deref() == Some(self.token.as_str()) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

pub(super) fn shipped_hu_catalog() -> (HuCatalogDir, Arc<flea::i18n::I18n>) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = HuCatalogDir::create_in(
        &std::env::temp_dir(),
        &format!("flea-hu-hidden-{}", std::process::id()),
        n,
    );
    let root = dir.path();
    for sub in ["default/i18n", "catalogs/en", "catalogs/hu"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    for (rel, body) in [
        (
            "default/i18n/locales.json",
            include_str!("../../../../src/i18n/fixtures/locales.json"),
        ),
        (
            "catalogs/en/flea.json",
            include_str!("../../../../i18n/en/flea.json"),
        ),
        (
            "catalogs/hu/flea.json",
            include_str!("../../../../i18n/hu/flea.json"),
        ),
        ("language", "hu"),
    ] {
        std::fs::write(root.join(rel), body).unwrap();
    }
    let catalog = Arc::new(flea::i18n::I18n::load(flea::i18n::Paths {
        omarchy: root.to_path_buf(),
        language_file: root.join("language"),
        catalogs: vec![root.join("catalogs")],
    }));
    assert_eq!(
        catalog.tr("settings.places.show_device"),
        "Megjelen\u{00ed}t\u{00e9}s"
    );
    (dir, catalog)
}

fn assert_hu_two_line_clips(view: &SettingsView, id: &str, ctx: &str) {
    let s = view.probe.bounds(&format!("{id}:show")).unwrap();
    let l = view.probe.bounds(&format!("{id}:label")).unwrap();
    let lm = view.probe.bounds(&format!("{id}:label:mask")).unwrap();
    let d = view.probe.bounds(&format!("{id}:disambig")).unwrap();
    let dm = view.probe.bounds(&format!("{id}:disambig:mask")).unwrap();
    assert!(
        l.size.width > px(0.) && l.right() <= lm.right() + px(0.5) && l.right() <= s.left(),
        "{ctx} {id}: label {l:?} must fit mask {lm:?} before Megjelenites {s:?}"
    );
    assert!(
        d.size.width > px(0.)
            && d.top() >= s.bottom() - px(0.5)
            && (f32::from(d.left()) - f32::from(l.left())).abs() <= 1.0
            && d.left() >= dm.left()
            && d.right() <= dm.right() + px(0.5),
        "{ctx} {id}: reflowed caption {d:?} must sit below Show {s:?} aligned to label {l:?} inside {dm:?}"
    );
}

#[test]
fn hungarian_560_text_20_reflows_onto_two_lines_with_distinct_visible_ink() {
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

    // 1. Places pane (Side::Rail keeps all 4 hidden rows unfocused on identical ground).
    let doc = flea::jsondoc::parse(&format!(r#"{{"places":{HU_FOUR_HIDDEN}}}"#)).unwrap();
    let store = Box::new(crate::window::settings::SessionStore {
        document: doc,
        patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    });
    let hu_places = Arc::clone(&hu);
    let window = crate::test_window::open_headless(&app, size(px(560.), px(720.)), |window, cx| {
        window.set_scale_factor(1.);
        let mut panel = Panel::new(
            store,
            crate::g2::settings_pages::Facts::default(),
            hu_places,
        );
        panel.show_section("places");
        cx.new(|cx| {
            let mut view = SettingsView::new(panel, cx);
            view.typeface = bench::bench_typeface().at_base(20);
            view.panel.side = crate::g2::settings_pages::panel::Side::Rail;
            window.focus(&view.focus, cx);
            view
        })
    })
    .unwrap();
    for _ in 0..3 {
        app.run_until_parked();
        window
            .update(&mut app, |view, _, _| {
                let last = view.panel.rows.iter().position(|r| r.id == ARC_2).unwrap();
                view.panel.cursor = last;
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
            for id in [BAK_P, BAK_U, ARC_1, ARC_2] {
                assert_hu_two_line_clips(view, id, "hu places t20");
            }
            for (name, a, b) in [("backup", BAK_P, BAK_U), ("archive", ARC_1, ARC_2)] {
                let ba = view.probe.clipped(&format!("{a}:disambig")).unwrap();
                let bb = view.probe.clipped(&format!("{b}:disambig")).unwrap();
                assert!(
                    boxes_differ_in_ink(&img, ba, bb, scale) > 0,
                    "hu places t20 {name}: captions must differ visually on equal unfocused ground"
                );
            }
        })
        .unwrap();

    // 2. Settings search for both Backup and Archive pairs on equal unfocused grounds.
    for (name, query, a, b) in [
        ("backup", "Backup", BAK_P, BAK_U),
        ("archive", "Archive", ARC_1, ARC_2),
    ] {
        let doc =
            flea::jsondoc::parse(&format!(r#"{{"places":{HU_SEARCH_WITH_ANCHORS}}}"#)).unwrap();
        let store = Box::new(crate::window::settings::SessionStore {
            document: doc,
            patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
        });
        let hu_search = Arc::clone(&hu);
        let sw = crate::test_window::open_headless(&app, size(px(560.), px(720.)), |window, cx| {
            window.set_scale_factor(1.);
            let mut panel = Panel::new(
                store,
                crate::g2::settings_pages::Facts::default(),
                hu_search,
            );
            panel.show_section("places");
            cx.new(|cx| {
                let mut view = SettingsView::new(panel, cx);
                view.typeface = bench::bench_typeface().at_base(20);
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
            let ctx = format!("hu search t20 {name}");
            assert_hu_two_line_clips(view, a, &ctx);
            assert_hu_two_line_clips(view, b, &ctx);
            let ba = view.probe.clipped(&format!("{a}:disambig")).unwrap();
            let bb = view.probe.clipped(&format!("{b}:disambig")).unwrap();
            assert!(
                boxes_differ_in_ink(&img, ba, bb, scale) > 0,
                "{ctx}: search captions must differ visually on equal unfocused ground"
            );
        })
        .unwrap();
    }
}

fn setup_hu_shell(
    cx: &mut TestAppContext,
    hu: &Arc<flea::i18n::I18n>,
    scroll_to: Option<&str>,
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, _service, mut vcx) = root_with(cx, HU_FOUR_HIDDEN, MULTI_DRIVE);
    vcx.simulate_accessibility_activation();
    vcx.simulate_resize(size(px(560.), px(720.)));
    shell.update(&mut vcx, |shell, cx| {
        let next_rev = shell.locale.revision + 1;
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: next_rev,
                catalog: Arc::clone(hu),
            },
            cx,
        );
    });
    open_places_settings(&shell, &mut vcx);
    vcx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            view.typeface = bench::bench_typeface().at_base(20);
            if let Some(target) = scroll_to {
                let idx = view.panel.rows.iter().position(|r| r.id == target).unwrap();
                view.panel.cursor = idx;
                view.panel.reveal();
            }
            cx.notify();
        });
    });
    native_frames(&mut vcx);
    (shell, vcx)
}

#[gpui::test]
fn hungarian_560_text_20_places_and_search_expose_a11y_and_restore_exact_ids(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_dir, hu) = shipped_hu_catalog();

    // 1. Places: apply shipped Hungarian catalog, verify a11y and exact restore of Archive 02.
    let (shell, mut vcx) = setup_hu_shell(cx, &hu, Some(ARC_2));
    let buttons = a11y_buttons(&mut vcx);
    assert!(buttons
        .iter()
        .any(|b| b == "Megjelen\u{00ed}t\u{00e9}s (Backup, partuuid:89abcdef)"));
    assert!(buttons
        .iter()
        .any(|b| b == "Megjelen\u{00ed}t\u{00e9}s (Backup, uuid:89abcdef)"));
    assert!(buttons.iter().any(
        |b| b.starts_with("Megjelen\u{00ed}t\u{00e9}s (Archive, \u{2026}") && b.ends_with("01)")
    ));
    assert!(buttons.iter().any(
        |b| b.starts_with("Megjelen\u{00ed}t\u{00e9}s (Archive, \u{2026}") && b.ends_with("02)")
    ));
    let pt = shell.read_with(&vcx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_hu_two_line_clips(view, ARC_2, "hu places-a11y");
        view.probe
            .bounds(&format!("{ARC_2}:show"))
            .unwrap()
            .center()
    });
    vcx.simulate_click(pt, Modifiers::none());
    native_frames(&mut vcx);
    let after = hidden_ids(&shell, &vcx);
    assert_eq!(after.len(), 3);
    assert!(after.contains(
        &"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01".into()
    ));
    assert!(!after.contains(
        &"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02".into()
    ));
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());

    // 2. Settings search: verify a11y and exact restore of Backup uuid.
    let (shell, mut scx) = setup_hu_shell(cx, &hu, None);
    scx.simulate_keystrokes("/ B a c k u p");
    native_frames(&mut scx);
    let buttons = a11y_buttons(&mut scx);
    assert!(buttons
        .iter()
        .any(|b| b == "Megjelen\u{00ed}t\u{00e9}s (Backup, partuuid:89abcdef)"));
    assert!(buttons
        .iter()
        .any(|b| b == "Megjelen\u{00ed}t\u{00e9}s (Backup, uuid:89abcdef)"));
    let pt = shell.read_with(&scx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_hu_two_line_clips(view, BAK_U, "hu search-a11y");
        view.probe
            .bounds(&format!("{BAK_U}:show"))
            .unwrap()
            .center()
    });
    scx.simulate_click(pt, Modifiers::none());
    native_frames(&mut scx);
    let after = hidden_ids(&shell, &scx);
    assert_eq!(after.len(), 3);
    assert!(after.contains(&"partuuid:01234567-89ab-cdef-0123-456789abcdef".into()));
    assert!(!after.contains(&"uuid:01234567-89ab-cdef-0123-456789abcdef".into()));
    shell.update(&mut scx, |shell, _| shell.stop_for_app_quit());
}
