use super::{
    host, in_atlas, ql_svg, raster_of, require_sandbox, use_preview_worker, wait_for_raster,
};
use flea_gui::g2::quick_look_overlay::QuickLook;
use gpui::{
    div, prelude::*, px, size, Context, DevicePixels, Entity, Render, RenderImage, Size, SvgSize,
    TestAppContext, VisualTestContext, Window,
};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

fn raster_size(cx: &mut VisualTestContext) -> Size<DevicePixels> {
    let bounds = cx.debug_bounds("pv1-picture").expect("pv1-picture draws");
    let twice = |extent| DevicePixels((f64::from(f32::from(extent)) * 2.).ceil() as i32);
    size(twice(bounds.size.width), twice(bounds.size.height))
}

fn held(cx: &mut VisualTestContext, seen: &[Arc<RenderImage>]) -> usize {
    seen.iter().filter(|image| in_atlas(cx, image)).count()
}

fn assert_session_atlas(cx: &mut VisualTestContext, seen: &[Arc<RenderImage>], phase: &str) {
    // These fitted SVGs stay below the byte cap, so the five-entry session limit controls eviction.
    const SESSION_RASTERS: usize = 5;
    let first_cached = seen.len().saturating_sub(SESSION_RASTERS);
    for (index, image) in seen.iter().enumerate() {
        assert_eq!(
            in_atlas(cx, image),
            index >= first_cached,
            "{phase}: raster {index} belongs in the atlas only while cached"
        );
    }
}

#[gpui::test]
fn svg_raster_tiles_follow_session_eviction_and_close(cx: &mut TestAppContext) {
    if !require_sandbox() {
        return;
    }
    let (cx, look) = host(cx, ql_svg());
    let first = wait_for_raster(cx, &look, None);
    assert!(in_atlas(cx, &first), "the drawn raster holds a tile");
    // The test window runs at scale 2, so the raster is exactly twice the logical fit.
    let want = raster_size(cx);
    assert_eq!(first.size(0), want, "the raster is twice the logical fit");
    let mut seen = vec![first.clone()];
    let mut prev = first;
    for step in 1..=20 {
        cx.simulate_resize(size(
            px(1100. - step as f32 * 13.),
            px(700. - step as f32 * 11.),
        ));
        let next = wait_for_raster(cx, &look, Some(prev.id.0));
        seen.push(next.clone());
        assert_session_atlas(cx, &seen, &format!("resize {step}"));
        prev = next;
    }
    look.update(cx, |look, cx| {
        look.action("expand", cx);
    });
    let full = wait_for_raster(cx, &look, Some(prev.id.0));
    seen.push(full.clone());
    assert_session_atlas(cx, &seen, "expand");
    prev = full;
    look.update(cx, |look, cx| look.close(cx));
    cx.executor().advance_clock(Duration::from_millis(
        flea::ui_logic_status_feedback::CLOSE_MS,
    ));
    cx.run_until_parked();
    assert_eq!(held(cx, &seen), 0, "close frees the held raster");
    look.update(cx, |look, cx| look.open(ql_svg(), true, cx));
    let again = wait_for_raster(cx, &look, Some(prev.id.0));
    assert!(in_atlas(cx, &again), "reopen: the new raster draws");
    assert_eq!(
        held(cx, &seen),
        0,
        "reopen: the closed session's tiles stay freed"
    );
}

#[gpui::test]
fn the_svg_raster_runs_off_the_ui_thread(cx: &mut TestAppContext) {
    if !require_sandbox() {
        return;
    }
    let (cx, look) = host(cx, ql_svg());
    let drawn = wait_for_raster(cx, &look, None);
    let calls = Arc::new(AtomicUsize::new(0));
    let heard = calls.clone();
    let slow = drawn.clone();
    // One UI update and frame ask for the raster; the 400 ms work must belong to the executor after it.
    let start = Instant::now();
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.set_svg_raster(Arc::new(move |_bytes, _size| {
                std::thread::sleep(Duration::from_millis(400));
                heard.fetch_add(1, Ordering::SeqCst);
                Ok(slow.clone())
            }));
            look.close(cx);
            look.open(ql_svg(), true, cx);
        });
        window.draw(cx).clear(cx);
    });
    let frame = start.elapsed();
    assert!(
        frame < Duration::from_millis(150),
        "the UI update and frame took {frame:?}, not the 400 ms raster"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the UI frame rasterized the vector itself"
    );
    // Only background tasks run here, so a raster the foreground update ran would not have run yet.
    while cx.dispatcher.tick(true) {}
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the background executor rasterized the vector before any foreground update"
    );
    assert!(
        raster_of(cx, &look).is_none(),
        "the foreground update has not stored it yet"
    );
    let landed = wait_for_raster(cx, &look, None);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the executor rasterized the vector once"
    );
    assert!(in_atlas(cx, &landed), "the landed raster draws");
    assert_eq!(
        landed.id.0, drawn.id.0,
        "the injected raster is the one drawn"
    );
}

#[gpui::test]
fn a_raster_past_one_second_is_drawn(cx: &mut TestAppContext) {
    if !require_sandbox() {
        return;
    }
    let (cx, look) = host(cx, ql_svg());
    let first = wait_for_raster(cx, &look, None);
    let renderer = cx.update(|_, cx| cx.svg_renderer());
    let calls = Arc::new(AtomicUsize::new(0));
    let heard = calls.clone();
    look.update(cx, |look, cx| {
        look.set_svg_raster(Arc::new(move |bytes, (w, h)| {
            // The rasterizer sleeps 1050 ms; the late raster still lands and draws.
            std::thread::sleep(Duration::from_millis(1050));
            heard.fetch_add(1, Ordering::SeqCst);
            let parsed = renderer.parse_svg(bytes).map_err(|e| e.to_string())?;
            let at = size(DevicePixels(w as i32), DevicePixels(h as i32));
            renderer
                .render_parsed(&parsed, SvgSize::ExactSize(at))
                .map_err(|e| e.to_string())
        }));
        look.close(cx);
        look.open(ql_svg(), true, cx);
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let landed = wait_for_raster(cx, &look, Some(first.id.0));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the rasterizer ran once");
    let want = raster_size(cx);
    assert_eq!(
        landed.size(0),
        want,
        "the late raster is drawn at the logical fit times scale"
    );
    assert!(in_atlas(cx, &landed), "the late raster holds its tile");
}

struct Mount {
    look: Entity<QuickLook>,
}

impl Render for Mount {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative();
        if self.look.read(cx).is_open() {
            root = root.child(self.look.clone());
        }
        root
    }
}

fn card(cx: &mut Context<Mount>) -> Entity<QuickLook> {
    let look = cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.observe(&look, |_, _, cx| cx.notify()).detach();
    look
}

#[gpui::test]
fn a_closed_svg_frees_its_tile_with_a_host_that_unmounts_the_card(cx: &mut TestAppContext) {
    if !require_sandbox() {
        return;
    }
    use_preview_worker();
    let (mount, cx) = cx.add_window_view(|_, cx| Mount { look: card(cx) });
    cx.simulate_resize(size(px(1100.), px(700.)));
    let look = mount.read_with(cx, |mount, _| mount.look.clone());
    look.update(cx, |look, cx| look.open(ql_svg(), true, cx));
    let first = wait_for_raster(cx, &look, None);
    assert!(in_atlas(cx, &first), "the raster draws");
    look.update(cx, |look, cx| look.close(cx));
    cx.executor().advance_clock(Duration::from_millis(
        flea::ui_logic_status_feedback::CLOSE_MS,
    ));
    cx.run_until_parked();
    assert!(
        !in_atlas(cx, &first),
        "close frees the tile even when the host never renders the closed card again"
    );
}
