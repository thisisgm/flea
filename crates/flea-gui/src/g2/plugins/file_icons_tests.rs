use super::*;
use crate::g2::context_menus::app_icons;
use flea::{jsondoc, protocol::RowFacts};
use gpui::{px, size, TestAppContext};
use std::time::{Duration, Instant};

const TEST_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" fill="#ff5500"/></svg>"##;
const TEST_GLOBS: &str =
    "50:image/svg+xml:*.svg\n50:video/matroska:*.mkv\n50:video/mp4:*.mp4\n50:text/plain:*.txt\n";
// Real shared-mime-info direction: alias first, canonical second.
const TEST_ALIASES: &str = "video/x-matroska video/matroska\n";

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
        let mut target_link = row("target-link.svg", false, 0o100644);
        target_link.link = Some("/tmp/logo.svg".into());
        assert_eq!(resolve_row(&target_link, cx), None);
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
    cx.run_until_parked_with_frame();

    let svg_key = svg_path.to_string_lossy().into_owned();
    let missing_key = missing_path.to_string_lossy().into_owned();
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
        cx.run_until_parked_with_frame();
    }

    app_icons::PAINTED.with(|p| *p.borrow_mut() = Some(Vec::new()));
    let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
    cx.run_until_parked_with_frame();
    let painted = app_icons::PAINTED
        .with(|p| p.borrow_mut().take())
        .unwrap_or_default();
    assert_eq!(
        painted,
        vec![svg_key.clone()],
        "mapped valid SVG icon must paint while missing icon and unmapped file fall back to built-in glyphs"
    );
    let state_ref = state.borrow();
    let visible = state_ref.visible();
    assert_eq!(visible.len(), 3);
    assert_eq!(visible[0].plugin_icon.as_deref(), Some(svg_key.as_str()));
    assert!(visible[0].painted_mark.get().is_none());
    assert_eq!(
        visible[1].plugin_icon.as_deref(),
        Some(missing_key.as_str()),
        "row 1 must resolve to the missing plugin icon before falling back"
    );
    assert!(
        visible[1].painted_mark.get().is_some(),
        "missing plugin icon file must fall back to Flea's built-in glyph"
    );
    assert!(
        visible[2].painted_mark.get().is_some(),
        "unmapped MIME type must keep Flea's built-in glyph"
    );
    drop(state_ref);

    // Failed image draw must restore the built-in mark rather than leaving an empty slot.
    app_icons::FORCE_PAINT_ERR.with(|flag| flag.set(true));
    app_icons::PAINTED.with(|p| *p.borrow_mut() = Some(Vec::new()));
    let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
    cx.run_until_parked_with_frame();
    app_icons::FORCE_PAINT_ERR.with(|flag| flag.set(false));
    let failed_painted = app_icons::PAINTED
        .with(|p| p.borrow_mut().take())
        .unwrap_or_default();
    assert!(failed_painted.is_empty());
    assert!(
        state.borrow().visible()[0].painted_mark.get().is_some(),
        "failed image draw must fall back to Flea's built-in glyph"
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
        image: Arc::new(crate::image_frame::still(buffer)),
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
    cx.run_until_parked_with_frame();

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
        cx.run_until_parked_with_frame();
    }

    app_icons::PAINTED.with(|p| *p.borrow_mut() = Some(Vec::new()));
    let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
    cx.run_until_parked_with_frame();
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
