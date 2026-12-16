use super::*;
use crate::g2::context_menus::app_icons;
use flea::{jsondoc, protocol::RowFacts};
use gpui::{px, size, AppContext, TestAppContext};
use std::time::{Duration, Instant};

const TEST_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" fill="#ff5500"/></svg>"##;
const TEST_GLOBS: &str =
    "50:image/svg+xml:*.svg\n50:video/matroska:*.mkv\n50:video/mp4:*.mp4\n50:text/plain:*.txt\n";
const TEST_ALIASES: &str = "video/matroska video/x-matroska\n";

fn row(name: &str, dir: bool, mode: u32) -> RowFacts {
    RowFacts {
        name: name.into(),
        dir,
        mode,
        icon: if dir { "folder" } else { "text-x-generic" }.into(),
        real_modes: true,
        ..RowFacts::default()
    }
}

#[gpui::test]
fn resolve_row_handles_exact_alias_wildcard_and_skips_dirs_and_symlinks(cx: &mut TestAppContext) {
    let answer = jsondoc::parse(
        r#"{"op":"file-icons","icons":{"image/svg+xml":"inkscape","video/x-matroska":"mkv-icon","video/*":"vlc"}}"#,
    )
    .unwrap();
    let map = FileIcons::from_answers([&answer]);
    cx.update(|cx| {
        assert!(!is_active(cx));
        assert_eq!(resolve_row(&row("logo.svg", false, 0o100644), cx), None);
        install_for_test(map, TEST_GLOBS, TEST_ALIASES, cx);
        assert!(is_active(cx));
        assert_eq!(
            resolve_row(&row("logo.svg", false, 0o100644), cx).as_deref(),
            Some("inkscape")
        );
        assert_eq!(
            resolve_row(&row("clip.mkv", false, 0o100644), cx).as_deref(),
            Some("mkv-icon")
        );
        assert_eq!(
            resolve_row(&row("movie.mp4", false, 0o100644), cx).as_deref(),
            Some("vlc")
        );
        assert_eq!(resolve_row(&row("notes.txt", false, 0o100644), cx), None);
        assert_eq!(resolve_row(&row("folder.svg", true, 0o040755), cx), None);
        assert_eq!(resolve_row(&row("link.svg", false, 0o120777), cx), None);
    });
}

#[gpui::test]
fn list_paints_plugin_icon_for_mapped_mime_and_falls_back_on_missing_icon(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("flea-plugin-file-icons-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let svg_path = dir.join("custom.svg");
    std::fs::write(&svg_path, TEST_SVG).unwrap();
    let missing_path = dir.join("missing.svg");
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"image/svg+xml":"{}","video/mp4":"{}"}}}}"#,
        flea::json::escape(&svg_path.to_string_lossy()),
        flea::json::escape(&missing_path.to_string_lossy()),
    ))
    .unwrap();
    let map = FileIcons::from_answers([&answer]);

    struct Host {
        held: std::rc::Rc<crate::list::pane::Held>,
        state: std::rc::Rc<std::cell::RefCell<crate::list::ListState>>,
    }
    impl gpui::Render for Host {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            crate::list::ListElement::new(
                std::rc::Rc::clone(&self.held),
                0.,
                0,
                std::rc::Rc::clone(&self.state),
            )
        }
    }

    let held = std::rc::Rc::new(crate::list::pane::Held {
        listing: 1,
        total: 3,
        start: 0,
        rows: vec![
            row("logo.svg", false, 0o100644),
            row("movie.mp4", false, 0o100644),
            row("notes.txt", false, 0o100644),
        ],
    });
    let state = std::rc::Rc::new(std::cell::RefCell::new(crate::list::ListState::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let window = cx.add_window(|_, cx| {
        install_for_test(map, TEST_GLOBS, TEST_ALIASES, cx);
        Host {
            held: std::rc::Rc::clone(&held),
            state: std::rc::Rc::clone(&state),
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(640.), px(240.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();

    let svg_key = svg_path.to_string_lossy().into_owned();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = window
            .read_with(cx, |_, _| ())
            .ok()
            .and_then(|()| {
                window
                    .update(cx, |_, window, cx| {
                        let mark = state.borrow().drawn.metrics.mark;
                        let side = (mark * window.scale_factor()).round().max(1.) as u32;
                        app_icons::held_at_side(&svg_key, side, cx).is_some()
                    })
                    .ok()
            })
            .unwrap_or(false);
        if ready || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }

    app_icons::PAINTED.with(|p| *p.borrow_mut() = Some(Vec::new()));
    let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
    cx.run_until_parked();
    let painted = app_icons::PAINTED
        .with(|p| p.borrow_mut().take())
        .unwrap_or_default();
    assert_eq!(
        painted,
        vec![svg_key],
        "mapped valid SVG icon must paint while missing icon and unmapped file fall back to built-in glyphs"
    );
    let state_ref = state.borrow();
    let visible = state_ref.visible();
    assert_eq!(visible.len(), 3);
    assert!(visible[0].plugin_icon.is_some());
    assert!(visible[0].painted_mark.get().is_none());
    assert!(
        visible[1].painted_mark.get().is_some(),
        "missing plugin icon file must fall back to Flea's built-in glyph"
    );
    assert!(
        visible[2].painted_mark.get().is_some(),
        "unmapped MIME type must keep Flea's built-in glyph"
    );
    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_dir(&dir);
}

#[gpui::test]
fn list_thumbnail_takes_priority_over_plugin_icon(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!(
        "flea-plugin-file-icons-thumb-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let svg_path = dir.join("custom.svg");
    std::fs::write(&svg_path, TEST_SVG).unwrap();
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"image/svg+xml":"{}","video/mp4":"{}"}}}}"#,
        flea::json::escape(&svg_path.to_string_lossy()),
        flea::json::escape(&svg_path.to_string_lossy()),
    ))
    .unwrap();
    let map = FileIcons::from_answers([&answer]);

    struct Host {
        held: std::rc::Rc<crate::list::pane::Held>,
        state: std::rc::Rc<std::cell::RefCell<crate::list::ListState>>,
    }
    impl gpui::Render for Host {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            crate::list::ListElement::new(
                std::rc::Rc::clone(&self.held),
                0.,
                0,
                std::rc::Rc::clone(&self.state),
            )
        }
    }

    let first = row("logo.svg", false, 0o100644);
    let second = row("movie.mp4", false, 0o100644);
    let held = std::rc::Rc::new(crate::list::pane::Held {
        listing: 1,
        total: 2,
        start: 0,
        rows: vec![first.clone(), second],
    });
    let state = std::rc::Rc::new(std::cell::RefCell::new(crate::list::ListState::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let buffer = image::RgbaImage::from_raw(1, 1, vec![10, 20, 30, 255]).unwrap();
    let thumbnail = Arc::new(crate::grid::element::Thumbnail {
        identity: crate::grid::element::Identity {
            name: first.name.clone(),
            size: first.size,
            mtime: first.mtime,
        },
        kind: crate::grid::element::PictureKind::Image,
        image: Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)])),
    });
    state.borrow().pictures.seed_ready(0, thumbnail);

    let window = cx.add_window(|_, cx| {
        install_for_test(map, TEST_GLOBS, TEST_ALIASES, cx);
        Host {
            held: std::rc::Rc::clone(&held),
            state: std::rc::Rc::clone(&state),
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(640.), px(240.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();

    let svg_key = svg_path.to_string_lossy().into_owned();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = window
            .update(cx, |_, window, cx| {
                let mark = state.borrow().drawn.metrics.mark;
                let side = (mark * window.scale_factor()).round().max(1.) as u32;
                app_icons::held_at_side(&svg_key, side, cx).is_some()
            })
            .unwrap_or(false);
        if ready || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }

    app_icons::PAINTED.with(|p| *p.borrow_mut() = Some(Vec::new()));
    let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
    cx.run_until_parked();
    let painted = app_icons::PAINTED
        .with(|p| p.borrow_mut().take())
        .unwrap_or_default();
    let state_ref = state.borrow();
    let visible = state_ref.visible();
    assert_eq!(state_ref.painted_pictures.get(), 1);
    assert!(
        visible[0].plugin_icon.is_none(),
        "decoded thumbnail must take priority over plugin icon"
    );
    assert!(visible[1].plugin_icon.is_some());
    assert_eq!(painted, vec![svg_key]);
    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_dir(&dir);
}

#[gpui::test]
fn sync_host_fetches_once_per_fingerprint_and_refreshes_on_settings_change(
    cx: &mut TestAppContext,
) {
    use crate::backend::{Backend, Event};
    use crate::g2::plugins::Host;
    use flea::ui_logic_plugin_settings::{manifest, wire};

    let (backend, mut lines) = Backend::test_lines();
    let output = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    assert_eq!(lines(), Some(wire::request_line(0, "list", "", Vec::new())));

    let parsed = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.icons","name":"Icons","version":"1.0.0","author":"Flea","description":"File icons.","kinds":["file-icons"],"entryPoints":{"run":"run"},"schema":[{"key":"useDesktopApps","label":"Use desktop apps","type":"boolean","defaultValue":false}],"fileIcons":{}}"#,
        false,
    )
    .unwrap();
    let listing = |enabled: bool, use_desktop: bool| {
        wire::listing_line(&wire::Listing {
            id: 1,
            plugins: vec![wire::Plugin {
                manifest: parsed.clone(),
                source: wire::Source::Unknown,
                enabled,
                failure: None,
                mark_path: String::new(),
                settings: vec![("useDesktopApps".into(), Value::Bool(use_desktop))],
                shelf: None,
            }],
        })
    };

    output
        .try_send(Event::Plugins(listing(true, false)))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let ready_request = lines().expect("expected ready probe for user file-icons plugin");
    assert!(
        ready_request.contains(r#""op":"ready""#),
        "got {ready_request}"
    );
    let ready_id = jsondoc::parse(&ready_request)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;

    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{ready_id},"ok":true,"message":{{"op":"ready"}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let fetch_request = lines().expect("expected initial file-icons fetch");
    assert!(
        fetch_request.contains(r#""op":"file-icons""#),
        "got {fetch_request}"
    );
    let fetch_id = jsondoc::parse(&fetch_request)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;

    // Repeated syncs (for example from a second window) must not re-request unchanged plugin state.
    cx.update(|cx| sync_host(&host, cx));
    assert_eq!(lines(), None);

    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{fetch_id},"ok":true,"message":{{"op":"file-icons","icons":{{"image/svg+xml":"inkscape"}}}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        sync_host(&host, cx);
        assert_eq!(lines(), None);
        let map = &cx.global::<FileIconService>().map;
        assert_eq!(map.resolve("image/svg+xml"), Some("inkscape"));
    });

    // Changing plugin settings updates the fingerprint and triggers one fresh request.
    output
        .try_send(Event::Plugins(listing(true, true)))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let refresh_request = lines().expect("settings change must trigger fresh file-icons fetch");
    assert!(
        refresh_request.contains(r#""op":"file-icons""#),
        "got {refresh_request}"
    );
    assert_eq!(lines(), None);

    // Disabling the plugin clears the active icon map and forgets its fingerprint.
    output
        .try_send(Event::Plugins(listing(false, true)))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        sync_host(&host, cx);
        assert!(cx.global::<FileIconService>().map.is_empty());
        assert!(cx.global::<FileIconService>().fetched.is_empty());
    });
}
