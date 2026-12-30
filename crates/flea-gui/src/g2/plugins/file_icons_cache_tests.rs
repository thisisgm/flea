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

fn row(name: &str) -> RowFacts {
    RowFacts {
        name: name.into(),
        dir: false,
        mode: 0o100644,
        icon: "text-x-generic".into(),
        real_modes: true,
        ..RowFacts::default()
    }
}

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

struct ListHost {
    held: Rc<crate::list::pane::Held>,
    state: Rc<RefCell<crate::list::ListState>>,
    height: Option<f32>,
}

impl gpui::Render for ListHost {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        register_owner(window, cx.entity_id(), cx);
        let list =
            crate::list::ListElement::new(Rc::clone(&self.held), 0., 0, Rc::clone(&self.state));
        if let Some(height) = self.height {
            div()
                .w(px(640.))
                .h(px(height))
                .child(list)
                .into_any_element()
        } else {
            list.into_any_element()
        }
    }
}

#[gpui::test]
fn over_capacity_list_prepaint_converges_without_eviction_thrash(cx: &mut TestAppContext) {
    let total = app_icons::MAX_HELD_ICONS + 4;
    let dir =
        std::env::temp_dir().join(format!("flea-plugin-file-icons-cap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut globs = String::new();
    let mut icon_pairs = Vec::with_capacity(total);
    let mut rows = Vec::with_capacity(total);
    let mut svg_paths = Vec::with_capacity(total);
    for index in 0..total {
        let svg_path = dir.join(format!("icon-{index}.svg"));
        std::fs::write(&svg_path, TEST_SVG).unwrap();
        let mime = format!("application/x-flea-cap-{index}");
        globs.push_str(&format!("50:{mime}:*.cap{index}\n"));
        icon_pairs.push(format!(
            r#""{mime}":"{}""#,
            flea::json::escape(&svg_path.to_string_lossy())
        ));
        rows.push(row(&format!("item-{index}.cap{index}")));
        svg_paths.push(svg_path);
    }
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{{}}}}}"#,
        icon_pairs.join(",")
    ))
    .unwrap();
    let map = FileIcons::from_answers([&answer]);
    let held = Rc::new(crate::list::pane::Held {
        listing: 1,
        total,
        start: 0,
        rows,
    });
    let state = Rc::new(RefCell::new(crate::list::ListState::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let window = cx.add_window(|_, cx| {
        install_for_test(map, &globs, "", cx);
        ListHost {
            held: Rc::clone(&held),
            state: Rc::clone(&state),
            height: Some((total as f32) * 34.),
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(640.), px((total as f32) * 34.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();
    assert_eq!(state.borrow().visible().len(), total);

    let first_key = svg_paths[0].to_string_lossy().into_owned();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = window
            .update(cx, |_, window, cx| {
                let mark = state.borrow().drawn.metrics.mark;
                let side = (mark * window.scale_factor()).round().max(1.) as u32;
                app_icons::held_at_side(&first_key, side, cx).is_some()
            })
            .unwrap_or(false);
        if ready || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }

    let starts_after_first = cx.read(app_icons::raster_starts);
    assert_eq!(
        starts_after_first,
        app_icons::MAX_HELD_ICONS,
        "over-capacity visible list must admit exactly MAX_HELD_ICONS rasters"
    );
    for _ in 0..4 {
        let _ = window.update(cx, |_, _, cx| cx.refresh_windows());
        cx.run_until_parked();
    }
    assert_eq!(
        cx.read(app_icons::raster_starts),
        starts_after_first,
        "subsequent frames on a stationary over-capacity list must launch zero extra rasters"
    );
    for svg_path in svg_paths {
        let _ = std::fs::remove_file(svg_path);
    }
    let _ = std::fs::remove_dir(&dir);
}

#[gpui::test]
fn load_for_refreshes_lru_order_for_already_held_icons(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| EmptyHost);
    let release = cx.update(app_icons::hold_completions);
    let keys: Vec<SharedString> = (0..=app_icons::MAX_HELD_ICONS)
        .map(|index| SharedString::from(format!("/nonexistent/lru-{index}.svg")))
        .collect();
    let _ = window.update(cx, |_, window, cx| {
        app_icons::load_for(
            keys[..app_icons::MAX_HELD_ICONS].to_vec(),
            16.,
            None,
            window,
            cx,
        );
    });
    cx.run_until_parked();

    // Frame 2 refreshes only key 0 (without admitting a new key), advancing its LRU stamp past key 1.
    let _ = window.update(cx, |_, window, cx| {
        app_icons::load_for(vec![keys[0].clone()], 16., None, window, cx);
    });
    cx.run_until_parked();

    // Frame 3 admits only keys[MAX]; key 0 is no longer in the active batch, so only its refreshed LRU keeps it alive over key 1.
    let _ = window.update(cx, |_, window, cx| {
        app_icons::load_for(
            vec![keys[app_icons::MAX_HELD_ICONS].clone()],
            16.,
            None,
            window,
            cx,
        );
        assert!(app_icons::is_held(&keys[0], 16., window, cx));
        assert!(!app_icons::is_held(&keys[1], 16., window, cx));
        assert!(app_icons::is_held(
            &keys[app_icons::MAX_HELD_ICONS],
            16.,
            window,
            cx
        ));
    });
    drop(release);
}

#[gpui::test]
fn disabling_plugin_icons_clears_window_eviction_protection(cx: &mut TestAppContext) {
    let answer =
        jsondoc::parse(r#"{"op":"file-icons","icons":{"image/svg+xml":"/nonexistent/a.svg"}}"#)
            .unwrap();
    let map = FileIcons::from_answers([&answer]);
    let held = Rc::new(crate::list::pane::Held {
        listing: 1,
        total: 1,
        start: 0,
        rows: vec![row("item.svg")],
    });
    let state = Rc::new(RefCell::new(crate::list::ListState::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let release = cx.update(app_icons::hold_completions);
    let window = cx.add_window(|_, cx| {
        install_for_test(map, "50:image/svg+xml:*.svg\n", "", cx);
        ListHost {
            held: Rc::clone(&held),
            state: Rc::clone(&state),
            height: None,
        }
    });
    let _ = window.update(cx, |_, window, cx| {
        window.resize(size(px(480.), px(160.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();
    let protected_key = SharedString::from("/nonexistent/a.svg");
    let mark = state.borrow().drawn.metrics.mark;
    let _ = window.update(cx, |_, window, cx| {
        assert!(app_icons::is_held(&protected_key, mark, window, cx));
    });

    // Drawing the listing after plugin deactivation releases its obsolete keys.
    let other_window = cx.add_window(|_, _| EmptyHost);
    cx.update(|cx| sync_map(Arc::default(), cx));
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let filler: Vec<SharedString> = (0..app_icons::MAX_HELD_ICONS)
        .map(|i| SharedString::from(format!("/nonexistent/fill-{i}.svg")))
        .collect();
    let _ = other_window.update(cx, |_, window, cx| {
        app_icons::load_for(filler, mark, None, window, cx);
        assert!(
            !app_icons::is_held(&protected_key, mark, window, cx),
            "stale plugin icon must be evictable by another window once plugin icons deactivate"
        );
    });
    drop(release);
}

#[gpui::test]
fn concurrent_windows_share_pending_wakeups_and_protect_visible_sets(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!(
        "flea-plugin-file-icons-win2-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let svg_path = dir.join("shared.svg");
    std::fs::write(&svg_path, TEST_SVG).unwrap();
    let svg_key = svg_path.to_string_lossy().into_owned();
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"image/svg+xml":"{}"}}}}"#,
        flea::json::escape(&svg_key),
    ))
    .unwrap();
    let map = FileIcons::from_answers([&answer]);
    let held = Rc::new(crate::list::pane::Held {
        listing: 1,
        total: 1,
        start: 0,
        rows: vec![row("shared.svg")],
    });
    let state_a = Rc::new(RefCell::new(crate::list::ListState::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let state_b = Rc::new(RefCell::new(crate::list::ListState::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let release = cx.update(app_icons::hold_completions);

    let window_a = cx.add_window(|_, cx| {
        install_for_test(map, "50:image/svg+xml:*.svg\n", "", cx);
        ListHost {
            held: Rc::clone(&held),
            state: Rc::clone(&state_a),
            height: None,
        }
    });
    let _ = window_a.update(cx, |_, window, cx| {
        window.resize(size(px(480.), px(160.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();

    // Window B prepaints while the shared raster is still pending, then Window A closes before completion.
    let window_b = cx.add_window(|_, _| ListHost {
        held: Rc::clone(&held),
        state: Rc::clone(&state_b),
        height: None,
    });
    let _ = window_b.update(cx, |_, window, cx| {
        window.resize(size(px(480.), px(160.)));
        cx.refresh_windows();
    });
    cx.run_until_parked();
    assert!(
        state_b.borrow().visible()[0].painted_mark.get().is_some(),
        "Window B must show fallback while raster is pending"
    );

    let _ = window_a.update(cx, |_, window, _| window.remove_window());
    cx.run_until_parked();
    drop(release);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| app_icons::has_pending_wakeup(window_b.into(), cx))
            || Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        cx.read(|cx| app_icons::has_pending_wakeup(window_b.into(), cx)),
        "Window B must have a pending icon completion wakeup after Window A closes"
    );
    app_icons::PAINTED.with(|p| *p.borrow_mut() = Some(Vec::new()));
    let ran = window_b
        .update(cx, |_, window, cx| window.run_next_frame_callbacks(cx))
        .unwrap();
    assert_eq!(ran, 1, "Window B must run its on_next_frame icon wakeup");
    cx.run_until_parked_with_frame();
    assert!(
        !cx.read(|cx| app_icons::has_pending_wakeup(window_b.into(), cx)),
        "Window B's on_next_frame wakeup must drain pending notification"
    );
    let painted = app_icons::PAINTED
        .with(|p| p.borrow_mut().take())
        .unwrap_or_default();
    assert!(
        painted.contains(&svg_key),
        "Window B must wake and paint shared icon after Window A closes; painted={painted:?}"
    );
    assert!(state_b.borrow().visible()[0].painted_mark.get().is_none());

    // Two concurrent windows whose combined visible icons exceed MAX_HELD_ICONS must not evict each other.
    let window_c = cx.add_window(|_, _| ListHost {
        held: Rc::clone(&held),
        state: Rc::new(RefCell::new(crate::list::ListState::new(
            crate::list::Typeface::omarchy_default(),
        ))),
        height: None,
    });
    let release_pair = cx.update(app_icons::hold_completions);
    let per_window = app_icons::MAX_HELD_ICONS / 2 + 22;
    assert!(per_window <= app_icons::MAX_HELD_ICONS && per_window * 2 > app_icons::MAX_HELD_ICONS);
    let set_b: Vec<SharedString> = (0..per_window)
        .map(|i| SharedString::from(format!("/nonexistent/win-b-{i}.svg")))
        .collect();
    let set_c: Vec<SharedString> = (0..per_window)
        .map(|i| SharedString::from(format!("/nonexistent/win-c-{i}.svg")))
        .collect();
    let _ = window_b.update(cx, |_, window, cx| {
        app_icons::load_for(set_b.clone(), 16., None, window, cx);
    });
    cx.run_until_parked();
    let _ = window_c.update(cx, |_, window, cx| {
        app_icons::load_for(set_c.clone(), 16., None, window, cx);
    });
    cx.run_until_parked();
    let starts_after_pair = cx.read(app_icons::raster_starts);
    let _ = window_b.update(cx, |_, window, cx| {
        assert!(
            set_b
                .iter()
                .all(|key| app_icons::is_held(key, 16., window, cx)),
            "Window C must not evict Window B's visible icons"
        );
        app_icons::load_for(set_b.clone(), 16., None, window, cx);
    });
    cx.run_until_parked();
    let _ = window_c.update(cx, |_, window, cx| {
        app_icons::load_for(set_c.clone(), 16., None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        cx.read(app_icons::raster_starts),
        starts_after_pair,
        "alternating frames across two over-capacity windows must not thrash"
    );
    drop(release_pair);
    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_dir(&dir);
}
