use super::*;
use crate::g2::context_menus::app_icons;
use flea::{jsondoc, protocol::RowFacts};
use gpui::{div, prelude::*, px, size, TestAppContext};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const TEST_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" fill="#ff5500"/></svg>"##;
const TEST_GLOBS: &str = "50:image/svg+xml:*.svg\n50:video/mp4:*.mp4\n50:text/plain:*.txt\n";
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
fn over_capacity_visible_set_converges_without_evicting_siblings(cx: &mut TestAppContext) {
    struct EmptyHost;
    impl gpui::Render for EmptyHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div()
        }
    }

    let window = cx.add_window(|_, _| EmptyHost);
    let keys: Vec<SharedString> = (0..(app_icons::MAX_HELD_ICONS + 8))
        .map(|index| SharedString::from(format!("/nonexistent/icon-{index}.svg")))
        .collect();
    let release = cx.update(app_icons::hold_completions);

    let after_first: Vec<bool> = window
        .update(cx, |_, window, cx| {
            app_icons::load_for(keys.clone(), 16., None, window, cx);
            keys.iter()
                .map(|key| app_icons::is_held(key, 16., window, cx))
                .collect()
        })
        .unwrap();
    assert_eq!(
        after_first.iter().filter(|held| **held).count(),
        app_icons::MAX_HELD_ICONS
    );

    // Repeating the same over-capacity visible set must preserve the exact same held working set.
    for _ in 0..2 {
        let next: Vec<bool> = window
            .update(cx, |_, window, cx| {
                app_icons::load_for(keys.clone(), 16., None, window, cx);
                keys.iter()
                    .map(|key| app_icons::is_held(key, 16., window, cx))
                    .collect()
            })
            .unwrap();
        assert_eq!(next, after_first);
    }
    drop(release);
}

#[gpui::test]
fn columns_paints_plugin_icon_skips_peek_symlinks_and_prioritizes_thumbnails(
    cx: &mut TestAppContext,
) {
    use crate::columns::{
        element::TrackElement,
        geometry::Slot,
        paint::{Focus, TrackPaint},
        peeks::Peeked,
        TrackRows, TrackState, TrackView,
    };

    let dir = std::env::temp_dir().join(format!(
        "flea-plugin-file-icons-cols-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let svg_path = dir.join("custom.svg");
    std::fs::write(&svg_path, TEST_SVG).unwrap();
    let svg_key = svg_path.to_string_lossy().into_owned();
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"image/svg+xml":"{}"}}}}"#,
        flea::json::escape(&svg_key),
    ))
    .unwrap();
    let map = FileIcons::from_answers([&answer]);

    let peek_json = jsondoc::parse(
        r#"{"t":"peeked","path":"/peek","hidden":false,"hiddenLast":false,"first":10,"n":2,"v":1,"w":true,"rows":[{"n":"logo.svg","d":false,"i":"image-x-generic"},{"n":"link.svg","d":false,"i":"image-x-generic","l":true}]}"#,
    )
    .unwrap();
    let peeked = Peeked::from_json(&peek_json).unwrap().unwrap();
    assert!(!peeked.rows[0].link);
    assert!(peeked.rows[1].link);

    struct ColumnsHost {
        views: Rc<[TrackView]>,
        paint: Rc<RefCell<TrackPaint>>,
    }
    impl gpui::Render for ColumnsHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            TrackElement::new(
                Rc::clone(&self.views),
                0,
                None,
                Rc::new(Focus::default()),
                0.,
                None,
                Rc::clone(&self.paint),
                Rc::default(),
            )
        }
    }

    let views: Rc<[TrackView]> = Rc::new([TrackView {
        slot: Slot::Child,
        x: 0.,
        width: 240.,
        path: "/peek".into(),
        rows: TrackRows::Peek(peeked.rows),
        dim: false,
        lifted: None,
        lifted_at: None,
        divider: false,
        state: TrackState::Rows,
        enabled: true,
    }]);
    let paint = Rc::new(RefCell::new(TrackPaint::new(
        crate::list::Typeface::omarchy_default(),
    )));

    let window = cx.add_window(|_, cx| {
        install_for_test(map, TEST_GLOBS, TEST_ALIASES, cx);
        ColumnsHost {
            views: Rc::clone(&views),
            paint: Rc::clone(&paint),
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(320.), px(200.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = window
            .update(cx, |_, window, cx| {
                let side = (16. * window.scale_factor()).round().max(1.) as u32;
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
    assert_eq!(
        painted,
        vec![svg_key],
        "Columns peek must paint plugin icon for logo.svg and skip peeked symlink link.svg"
    );
    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_dir(&dir);
}

#[gpui::test]
fn grid_paints_plugin_icon_prioritizes_thumbnail_and_falls_back(cx: &mut TestAppContext) {
    use crate::grid::{
        element::{Clip, Decor, GridElement, GridState, Identity, Overlay, PictureKind, Thumbnail},
        geometry::Metrics,
        FocusSnapshot, GridView,
    };

    let dir = std::env::temp_dir().join(format!(
        "flea-plugin-file-icons-grid-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let svg_path = dir.join("custom.svg");
    std::fs::write(&svg_path, TEST_SVG).unwrap();
    let missing_path = dir.join("missing.svg");
    let svg_key = svg_path.to_string_lossy().into_owned();
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"image/svg+xml":"{}","video/mp4":"{}"}}}}"#,
        flea::json::escape(&svg_key),
        flea::json::escape(&missing_path.to_string_lossy()),
    ))
    .unwrap();
    let map = FileIcons::from_answers([&answer]);

    let first = row("thumb.svg", false, 0o100644);
    let second = row("icon.svg", false, 0o100644);
    let third = row("missing.mp4", false, 0o100644);
    let held = Rc::new(crate::list::pane::Held {
        listing: 1,
        total: 3,
        start: 0,
        rows: vec![first.clone(), second, third],
    });
    let buffer = image::RgbaImage::from_raw(1, 1, vec![10, 20, 30, 255]).unwrap();
    let thumbnail = Arc::new(Thumbnail {
        identity: Identity {
            name: first.name.clone(),
            size: first.size,
            mtime: first.mtime,
        },
        kind: PictureKind::Image,
        image: Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)])),
    });
    struct GridDecor {
        thumbnail: Arc<Thumbnail>,
    }
    impl Decor for GridDecor {
        fn thumbnail(&self, listing: usize) -> Option<Arc<Thumbnail>> {
            (listing == 0).then(|| Arc::clone(&self.thumbnail))
        }
        fn clip(&self, listing: usize) -> Option<Clip> {
            (listing == 1).then(|| Clip {
                cut: true,
                key: SharedString::from("cut"),
                svg: TEST_SVG.as_bytes(),
            })
        }
    }
    let decor: Rc<dyn Decor> = Rc::new(GridDecor { thumbnail });
    let state = Rc::new(RefCell::new(GridState::new(gpui::font("JetBrains Mono"))));

    struct GridHost {
        held: Rc<crate::list::pane::Held>,
        decor: Rc<dyn Decor>,
        state: Rc<RefCell<GridState>>,
    }
    impl gpui::Render for GridHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div().size_full().child(GridElement::new(
                Rc::clone(&self.held),
                None,
                GridView::new(Metrics::board(), (640., 300.)),
                Rc::new(FocusSnapshot::default()),
                Rc::clone(&self.decor),
                Overlay::default(),
                Rc::clone(&self.state),
            ))
        }
    }

    let window = cx.add_window(|_, cx| {
        install_for_test(map, TEST_GLOBS, TEST_ALIASES, cx);
        GridHost {
            held: Rc::clone(&held),
            decor: Rc::clone(&decor),
            state: Rc::clone(&state),
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(640.), px(300.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = window
            .update(cx, |_, window, cx| {
                let mark_width = state
                    .borrow()
                    .layout
                    .as_ref()
                    .and_then(|layout| {
                        state
                            .borrow()
                            .drawn()
                            .first()
                            .map(|d| layout.mark(d.slot).width)
                    })
                    .unwrap_or(32.);
                let side = (mark_width * window.scale_factor()).round().max(1.) as u32;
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
    assert_eq!(
        painted,
        vec![svg_key],
        "Grid must paint plugin icon for icon.svg, keep thumbnail on thumb.svg, and fall back on missing.mp4"
    );
    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_dir(&dir);
}
