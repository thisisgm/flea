//! A Grid keeps tile-sized pictures nearest its viewport, inside its budget, and hands their buffers back once.
use super::{
    faded_tests::MarkHost,
    retain::{evict, pixel_budget},
    slot_decode_tests::{deliver, open, pictures, settle_local, step, thumbed, Sandbox},
    surface::Want,
    Map, Pictures, Slot,
};
use crate::{
    grid::element::{Identity, PictureKind, Thumbnail},
    heap_trim::calls,
    state::Shell,
    window::startup::View,
};
use gpui::{RenderImage, TestAppContext, WindowHandle};
use std::{rc::Rc, sync::Arc, time::Duration};

fn identity(row: usize) -> Identity {
    Identity {
        name: format!("{row}.png"),
        size: 1,
        mtime: 1,
    }
}

fn image(side: u32) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(side, side),
    )]))
}

fn ready(row: usize, side: u32) -> Slot {
    Slot::Ready {
        file: String::new(),
        picture: Arc::new(Thumbnail {
            identity: identity(row),
            kind: PictureKind::Image,
            image: image(side),
        }),
        image: true,
        capped: Some(side),
        redecoding: None,
    }
}

fn grid(edge: u32, first: usize, last: usize) -> Map {
    Map {
        target: Some(edge),
        drawn: Some(Want {
            span: (first, last),
            only: None,
        }),
        ..Map::default()
    }
}

fn held(map: &Map) -> Vec<usize> {
    let mut rows: Vec<usize> = map.order.iter().copied().collect();
    rows.sort_unstable();
    rows
}

fn at_scale(cx: &mut TestAppContext, handle: WindowHandle<Shell>, scale: f32) {
    gpui::VisualTestContext::from_window(handle.into(), cx).simulate_scale_factor_change(scale);
}

pub(super) fn tile_px(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> u32 {
    handle
        .update(cx, |shell, window, _| {
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            super::device_edge(grid.view.thumb.pixels(), window.scale_factor())
        })
        .unwrap()
}

#[gpui::test]
fn a_grid_tile_decodes_to_its_painted_pixels_and_follows_zoom_and_scale(cx: &mut TestAppContext) {
    let dir = Sandbox::new("grid-tile");
    let path = dir.0.join("big.png");
    image::RgbaImage::from_fn(256, 128, |x, y| image::Rgba([x as u8, y as u8, 90, 255]))
        .save(&path)
        .unwrap();
    let (handle, mut lines) = open(cx, View::Grid);
    at_scale(cx, handle, 1.);
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &path.to_string_lossy()));
    for (name, scale, edge) in [
        ("medium", 1., 64),
        ("medium", 1.25, 80),
        ("medium", 1.5, 96),
        ("medium", 2., 128),
        ("largest", 1., 256),
        ("small", 1., 48),
        ("xlarge", 1., 128),
    ] {
        at_scale(cx, handle, scale);
        handle
            .update(cx, |shell, _, _| {
                let data = format!(r#"{{"preview":{{"thumbSize":"{name}"}}}}"#);
                shell.launch.settings.data = flea::jsondoc::parse(&data).unwrap();
                assert!(!shell.panes[0].as_ref().unwrap().pane.busy());
            })
            .unwrap();
        for _ in 0..2 {
            step(cx, handle);
            cx.run_until_parked();
        }
        step(cx, handle);
        assert_eq!(tile_px(cx, handle), edge);
        handle
            .update(cx, |shell, _, _| {
                let pictures = pictures(shell);
                let map = pictures.map.borrow();
                let Some(Slot::Ready { picture, .. }) = map.slots.get(&0) else {
                    panic!("no picture for {name} at {scale}");
                };
                assert_eq!(picture.decoded(), (edge, edge / 2), "{name} at {scale}");
                assert_eq!(map.retained_pixels(), u64::from(edge * edge / 2));
                assert!(
                    !map.refinements.contains_key(&0),
                    "a tile-sized picture never reads its source again"
                );
                drop(map);
                assert_eq!(pictures.quality_pixels(0), Some(((edge, edge / 2), true)));
                let host = shell.panes[0].as_ref().unwrap();
                let state = host.grid.as_ref().unwrap().state.borrow();
                let drawn = state.drawn_row(0).unwrap().picture.unwrap();
                for (side, want) in [(drawn.width, edge), (drawn.height, edge / 2)] {
                    let device = f64::from(side) * f64::from(scale);
                    assert!((device - f64::from(want)).abs() < 0.01, "{device} {want}");
                }
            })
            .unwrap();
    }
}

#[test]
fn eviction_drops_the_row_farthest_from_the_viewport_first() {
    let mut map = grid(8, 196, 203);
    for row in [180, 0, 196, 200, 203, 210, 221] {
        map.remember(row, ready(row, 8));
    }
    for kept in [
        vec![180, 196, 200, 203, 210, 221],
        vec![180, 196, 200, 203, 210],
        vec![196, 200, 203, 210],
        vec![196, 200, 203],
        vec![196, 200, 203],
    ] {
        let budget = map.retained_pixels() - 64;
        evict(&mut map, &[], budget);
        assert_eq!(held(&map), kept);
    }

    let mut tied = grid(8, 10, 12);
    for row in [14, 8, 11] {
        tied.remember(row, ready(row, 8));
    }
    evict(&mut tied, &[], 2 * 64);
    assert_eq!(held(&tied), [8, 11], "the older of two equals leaves");
}

#[test]
fn the_record_cap_drops_far_rows_and_a_filter_counts_view_places() {
    let mut map = grid(8, 200, 215);
    let cap = map.slot_cap();
    for row in 0..=cap {
        map.remember(row, ready(row, 8));
    }
    assert_eq!(map.order.len(), cap);
    assert!(!map.slots.contains_key(&0) && map.slots.contains_key(&180));

    let shown: Rc<[usize]> = Rc::from([900, 5, 40, 7, 300, 1]);
    let mut filtered = Map {
        drawn: Some(Want {
            span: (7, 40),
            only: Some((shown, 2, 4)),
        }),
        ..grid(8, 0, 0)
    };
    for row in [900, 5, 40, 7, 300, 1, 20] {
        filtered.remember(row, ready(row, 8));
    }
    for gone in [20, 900, 1, 5, 300] {
        let budget = filtered.retained_pixels() - 64;
        evict(&mut filtered, &[], budget);
        assert!(!filtered.slots.contains_key(&gone), "{gone} leaves next");
    }
    assert_eq!(held(&filtered), [7, 40]);
}

#[test]
fn a_decoded_tile_is_paid_for_at_once_and_a_tight_budget_keeps_scroll_back() {
    let pictures = Pictures::default();
    *pictures.map.borrow_mut() = grid(256, 100, 107);
    let budget = pixel_budget(&pictures.map.borrow());
    assert_eq!(budget * 4, 16 << 20);
    for row in 0..108 {
        let decoded = super::decode::Decoded {
            image: image(256),
            capped: Some(256),
        };
        pictures.decoded(row, String::new(), identity(row), true, Some(decoded));
        assert!(pictures.retained_pixels() <= budget, "over budget at {row}");
    }
    assert_eq!(held(&pictures.map.borrow()), (44..108).collect::<Vec<_>>());

    // Medium tiles: every record the cap and pixel budget allow fits, well past the 128 full-size thumbnails held before.
    for (edge, mib) in [(64, 5), (128, 16)] {
        let mut map = grid(edge, 100, 139);
        let budget = pixel_budget(&map);
        assert!(budget * 4 <= mib << 20);
        let expected = map
            .slot_cap()
            .min((budget / (u64::from(edge) * u64::from(edge))) as usize);
        for row in 0..(expected + 40) {
            map.remember(row, ready(row, edge));
        }
        assert_eq!(map.order.len(), expected);
    }

    let mut moved = grid(256, 0, 63);
    for row in 0..64 {
        moved.remember(row, ready(row, 256));
    }
    moved.target = Some(64);
    moved.drawn = Some(Want {
        span: (40, 47),
        only: None,
    });
    moved.trim();
    assert!(moved.retained_pixels() <= pixel_budget(&moved));
    assert!((40..48).all(|row| moved.slots.contains_key(&row)));
}

#[test]
fn a_large_qhd_grid_holds_one_full_screen_of_scroll_back() {
    // A 2560x1440 Grid draws 150 tiles (15x10); scrolling one full screen down and back must keep every first-screen tile.
    for edge in [64, 96] {
        let mut map = grid(edge, 0, 149);
        assert!(
            map.slot_cap() >= 300,
            "slot cap must cover two full screens"
        );
        for row in 0..150 {
            map.remember(row, ready(row, edge));
        }
        map.drawn = Some(Want {
            span: (150, 299),
            only: None,
        });
        for row in 150..300 {
            map.remember(row, ready(row, edge));
        }
        assert!(map.retained_pixels() <= pixel_budget(&map));
        for row in 0..150 {
            assert!(
                matches!(map.slots.get(&row), Some(Slot::Ready { .. })),
                "edge={edge}: first-screen row {row} was evicted during one-screen scroll-down"
            );
        }
        map.drawn = Some(Want {
            span: (0, 149),
            only: None,
        });
        map.trim();
        for row in 0..150 {
            assert!(
                matches!(map.slots.get(&row), Some(Slot::Ready { .. })),
                "edge={edge}: first-screen row {row} was missing after scroll-back"
            );
        }
    }
}

#[gpui::test]
fn a_batch_of_evictions_gives_the_heap_back_once_and_then_idles(cx: &mut TestAppContext) {
    let pictures = Pictures::default();
    *pictures.map.borrow_mut() = grid(8, 0, 1);
    for row in 0..40 {
        pictures.map.borrow_mut().remember(row, ready(row, 8));
    }
    let window = cx.add_window(|_, _| MarkHost);
    let flush = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, cx| pictures.flush_retired(window, cx))
            .unwrap();
        cx.run_until_parked();
    };
    let before = calls();
    flush(cx);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(calls(), before, "nothing left, so nothing is given back");

    for rows in [30, 20, 10] {
        evict(&mut pictures.map.borrow_mut(), &[], rows * 64);
        flush(cx);
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    assert_eq!(calls(), before, "a moving Grid never trims mid-scroll");
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    assert_eq!(calls(), before + 1);

    let _ = pictures.map.borrow_mut().release();
    flush(cx);
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    assert_eq!(calls(), before + 2, "leaving the Grid gives its tiles back");
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(calls(), before + 2, "a resting Grid never wakes again");
}
