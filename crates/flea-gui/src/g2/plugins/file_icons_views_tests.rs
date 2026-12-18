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
    use crate::grid::element::{pictures::Pictures, Identity, PictureKind, Thumbnail};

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

    let thumb_row = row("thumb.svg", false, 0o100644);
    let active_row = row("active.svg", false, 0o100644);
    let held = Rc::new(crate::list::pane::Held {
        listing: 1,
        total: 2,
        start: 0,
        rows: vec![thumb_row.clone(), active_row],
    });
    let pictures = Rc::new(Pictures::default());
    let buffer = image::RgbaImage::from_raw(1, 1, vec![10, 20, 30, 255]).unwrap();
    pictures.seed_ready(
        0,
        Arc::new(Thumbnail {
            identity: Identity {
                name: thumb_row.name.clone(),
                size: thumb_row.size,
                mtime: thumb_row.mtime,
            },
            kind: PictureKind::Image,
            image: Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)])),
        }),
    );

    let peek_json = jsondoc::parse(
        r#"{"t":"peeked","path":"/peek","hidden":false,"hiddenLast":false,"first":10,"n":2,"v":1,"w":true,"rows":[{"n":"logo.svg","d":false,"i":"image-x-generic"},{"n":"link.svg","d":false,"i":"image-x-generic","l":true}]}"#,
    )
    .unwrap();
    let peeked = Peeked::from_json(&peek_json).unwrap().unwrap();
    assert!(!peeked.rows[0].link);
    assert!(peeked.rows[1].link);

    struct ColumnsHost {
        views: Rc<[TrackView]>,
        held: Rc<crate::list::pane::Held>,
        pictures: Rc<Pictures>,
        active_paint: Rc<RefCell<TrackPaint>>,
        peek_paint: Rc<RefCell<TrackPaint>>,
    }
    impl gpui::Render for ColumnsHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div()
                .flex()
                .size_full()
                .child(
                    TrackElement::new(
                        Rc::clone(&self.views),
                        0,
                        Some(Rc::clone(&self.held)),
                        Rc::new(Focus::default()),
                        0.,
                        None,
                        Rc::clone(&self.active_paint),
                        Rc::default(),
                    )
                    .with_pictures(Rc::clone(&self.pictures)),
                )
                .child(TrackElement::new(
                    Rc::clone(&self.views),
                    1,
                    None,
                    Rc::new(Focus::default()),
                    0.,
                    None,
                    Rc::clone(&self.peek_paint),
                    Rc::default(),
                ))
        }
    }

    let views: Rc<[TrackView]> = Rc::new([
        TrackView {
            slot: Slot::Active,
            x: 0.,
            width: 240.,
            path: "/active".into(),
            rows: TrackRows::Listing,
            dim: false,
            lifted: None,
            lifted_at: None,
            divider: true,
            state: TrackState::Rows,
            enabled: true,
        },
        TrackView {
            slot: Slot::Child,
            x: 240.,
            width: 240.,
            path: "/peek".into(),
            rows: TrackRows::Peek(peeked.rows),
            dim: false,
            lifted: None,
            lifted_at: None,
            divider: false,
            state: TrackState::Rows,
            enabled: true,
        },
    ]);
    let active_paint = Rc::new(RefCell::new(TrackPaint::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let peek_paint = Rc::new(RefCell::new(TrackPaint::new(
        crate::list::Typeface::omarchy_default(),
    )));

    let window = cx.add_window(|_, cx| {
        install_for_test(map, TEST_GLOBS, TEST_ALIASES, cx);
        ColumnsHost {
            views: Rc::clone(&views),
            held: Rc::clone(&held),
            pictures: Rc::clone(&pictures),
            active_paint: Rc::clone(&active_paint),
            peek_paint: Rc::clone(&peek_paint),
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(520.), px(200.)));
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
        vec![svg_key.clone(), svg_key],
        "Columns must keep thumbnail on active thumb.svg, paint active.svg and peek logo.svg, and skip peek symlink link.svg"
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
    let missing_key = missing_path.to_string_lossy().into_owned();
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"image/svg+xml":"{}","video/mp4":"{}"}}}}"#,
        flea::json::escape(&svg_key),
        flea::json::escape(&missing_key),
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
    CUT_VEILS.with(|v| *v.borrow_mut() = Some(Vec::new()));
    let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
    cx.run_until_parked();
    let painted = app_icons::PAINTED
        .with(|p| p.borrow_mut().take())
        .unwrap_or_default();
    let veils = CUT_VEILS
        .with(|v| v.borrow_mut().take())
        .unwrap_or_default();
    assert_eq!(
        painted,
        vec![svg_key.clone()],
        "Grid must paint plugin icon for icon.svg, keep thumbnail on thumb.svg, and fall back on missing.mp4"
    );
    assert_eq!(
        veils.len(),
        1,
        "cut plugin-icon tile must paint one dimming veil over its icon"
    );
    assert_eq!(veils[0].0, svg_key);
    assert!(
        (veils[0].1.a - (1. - crate::list::CUT_DIM)).abs() < 1e-4,
        "cut veil alpha must match 1 - CUT_DIM, got {}",
        veils[0].1.a
    );
    let state_ref = state.borrow();
    let drawn = state_ref.drawn();
    assert_eq!(drawn.len(), 3);
    assert!(
        drawn[0].plugin_icon.is_none(),
        "decoded thumbnail must take priority over plugin icon"
    );
    assert_eq!(drawn[1].plugin_icon.as_deref(), Some(svg_key.as_str()));
    assert!(drawn[1].painted_mark.get().is_none());
    assert_eq!(
        drawn[2].plugin_icon.as_deref(),
        Some(missing_key.as_str()),
        "missing.mp4 must resolve its plugin icon before falling back"
    );
    assert!(
        drawn[2].painted_mark.get().is_some(),
        "missing.mp4 must fall back to Flea's built-in glyph"
    );
    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_dir(&dir);
}
