//! Coverage for RGB/Grey/GreyAlpha PNG decode, non-PNG fallback, Dual/Columns targets, and HiDPI upgrade failure.
use super::{
    decode::{decode_png, fit_edge},
    retain_tests::tile_px,
    slot_decode_tests::{
        deliver, open, pictures, settle_local, slot_px, step, switch, thumbed, Sandbox,
    },
    surface::Surface,
    wire::decode_target,
    Slot,
};
use crate::{list::Typeface, window::startup::View};
use gpui::{TestAppContext, VisualTestContext};
use std::{fs::File, io::BufWriter, path::Path, time::Duration};

fn write_png(
    dir: &Sandbox,
    name: &str,
    w: u32,
    h: u32,
    color: png::ColorType,
    pixels: &[u8],
) -> String {
    let path = dir.0.join(name);
    let file = File::create(&path).unwrap();
    let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .unwrap()
        .write_image_data(pixels)
        .unwrap();
    path.to_string_lossy().into_owned()
}

fn assert_bgra_near(bytes: &[u8], want: [u8; 4], tol: i16) {
    assert!(!bytes.is_empty() && bytes.len().is_multiple_of(4));
    for px in bytes.as_chunks::<4>().0 {
        for i in 0..4 {
            assert!(
                (i16::from(px[i]) - i16::from(want[i])).abs() <= tol,
                "channel {i}: got {}, want {} (tol {tol})",
                px[i],
                want[i]
            );
        }
    }
}

#[test]
fn rgb_grey_and_grey_alpha_pngs_decode_downscaled_and_full_in_bgra() {
    let dir = Sandbox::new("png-formats");
    let count = 256 * 128;
    let rgb_raw: Vec<u8> = [200u8, 110, 30].repeat(count);
    let grey_raw = vec![142u8; count];
    let ga_raw: Vec<u8> = [180u8, 120].repeat(count);

    let rgb = write_png(&dir, "rgb.png", 256, 128, png::ColorType::Rgb, &rgb_raw);
    let grey = write_png(
        &dir,
        "grey.png",
        256,
        128,
        png::ColorType::Grayscale,
        &grey_raw,
    );
    let ga = write_png(
        &dir,
        "ga.png",
        256,
        128,
        png::ColorType::GrayscaleAlpha,
        &ga_raw,
    );

    let cases = [
        (&rgb, [30, 110, 200, 255]),
        (&grey, [142, 142, 142, 255]),
        (&ga, [180, 180, 180, 120]),
    ];
    for (path, want_bgra) in cases {
        let down = decode_png(Path::new(path), Some(24)).unwrap();
        assert_eq!(
            (down.image.size(0).width.0, down.image.size(0).height.0),
            (24, 12)
        );
        assert_eq!(down.capped, Some(24));
        assert_bgra_near(down.image.as_bytes(0).unwrap(), want_bgra, 2);

        let full = decode_png(Path::new(path), None).unwrap();
        assert_eq!(
            (full.image.size(0).width.0, full.image.size(0).height.0),
            (256, 128)
        );
        assert_eq!(full.capped, None);
        assert_bgra_near(full.image.as_bytes(0).unwrap(), want_bgra, 0);
    }

    // Grayscale downscale must broadcast luma identically across B, G, and R with opaque alpha.
    let g_down = decode_png(Path::new(&grey), Some(24)).unwrap();
    for px in g_down.image.as_bytes(0).unwrap().as_chunks::<4>().0 {
        assert_eq!(px[0], px[1]);
        assert_eq!(px[1], px[2]);
        assert_eq!(px[3], 255);
    }
}

#[gpui::test]
fn non_png_fallback_decodes_slot_sized_upgrades_and_rejects_invalid(cx: &mut TestAppContext) {
    let dir = Sandbox::new("non-png");
    let big_path = dir.0.join("big.jpg");
    image::RgbImage::from_pixel(256, 128, image::Rgb([200, 100, 40]))
        .save(&big_path)
        .unwrap();
    let tiny_path = dir.0.join("tiny.jpg");
    image::RgbImage::from_pixel(16, 12, image::Rgb([50, 150, 220]))
        .save(&tiny_path)
        .unwrap();
    let bad_path = dir.0.join("corrupt.bin");
    std::fs::write(&bad_path, b"not-a-valid-image-payload").unwrap();

    // Fast PNG path must decline non-PNG signatures so spawn_file routes them to the fallback loader.
    assert!(decode_png(&big_path, Some(24)).is_none());

    let big = big_path.to_string_lossy().into_owned();
    let tiny = tiny_path.to_string_lossy().into_owned();
    let bad = bad_path.to_string_lossy().into_owned();
    let (handle, mut lines) = open(cx, View::List);
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &big));
    deliver(cx, handle, &thumbed(1, &tiny));
    deliver(cx, handle, &thumbed(2, &bad));
    cx.run_until_parked();
    step(cx, handle);

    let spx = slot_px(cx, handle);
    let (row0, row1, row2_failed) = handle
        .update(cx, |shell, _, _| {
            let pics = pictures(shell);
            let map = pics.map.borrow();
            let info = |row: usize| match map.slots.get(&row) {
                Some(Slot::Ready {
                    picture, capped, ..
                }) => Some((
                    picture.decoded(),
                    *capped,
                    picture.image.as_bytes(0).unwrap().to_vec(),
                )),
                _ => None,
            };
            (
                info(0),
                info(1),
                matches!(map.slots.get(&2), Some(Slot::Failed { .. })),
            )
        })
        .unwrap();
    let (size0, cap0, bytes0) = row0.unwrap();
    assert_eq!(size0, fit_edge((256, 128), spx));
    assert_eq!(cap0, Some(spx));
    assert_bgra_near(&bytes0, [40, 100, 200, 255], 8);
    let (size1, cap1, _) = row1.unwrap();
    assert_eq!(size1, (16, 12));
    assert_eq!(cap1, None);
    assert!(row2_failed);

    switch(cx, handle, View::Grid);
    let upgraded = handle
        .update(cx, |shell, _, _| {
            match pictures(shell).map.borrow().slots.get(&0) {
                Some(Slot::Ready {
                    picture, capped, ..
                }) => Some((picture.decoded(), *capped)),
                _ => None,
            }
        })
        .unwrap();
    let edge = tile_px(cx, handle);
    assert_eq!(upgraded, Some(((edge, edge / 2), Some(edge))));
}

#[gpui::test]
fn decode_target_uses_dual_mark_and_columns_picture_box(cx: &mut TestAppContext) {
    let (handle, _lines) = open(cx, View::List);
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            for base in [14u32, 18] {
                host.list
                    .borrow_mut()
                    .set_typeface(Typeface::omarchy_default().at_base(base));
                let metrics = host.list.borrow().file_metrics();
                let col_side =
                    crate::columns::geometry::picture_box(&metrics, host.columns_rows().1).2;
                for scale in [1.0f32, 2.0] {
                    let want = |side: f32| Some(((side * scale).ceil() as u32).max(1));
                    let grid = decode_target(host, Surface::Grid, View::Grid, scale);
                    let list = decode_target(host, Surface::List, View::List, scale);
                    let dual = decode_target(host, Surface::List, View::Dual, scale);
                    let cols = decode_target(host, Surface::Columns, View::Columns, scale);
                    let tile = host.grid.as_ref().map(|grid| grid.view.thumb.pixels());
                    assert_eq!(grid, tile.and_then(want));
                    assert_eq!(list, want(metrics.slot));
                    assert_eq!(dual, want(metrics.mark));
                    assert_eq!(cols, want(col_side));
                    assert_ne!(dual, list);
                    assert_ne!(dual, cols);
                    // Columns' rows are List's height here, so its thumbnail fills the same slot.
                    assert_eq!(cols, list);
                }
            }
            host.list
                .borrow_mut()
                .set_typeface(Typeface::omarchy_default());
        })
        .unwrap();

    handle
        .update(cx, |shell, _, _| {
            shell.view = View::Dual;
        })
        .unwrap();
    step(cx, handle);
    let (dual_view, dual_target, want_dual) = handle
        .update(cx, |shell, window, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let mark = host.list.borrow().file_metrics().mark;
            (
                shell.shown_view(),
                pictures(shell).map.borrow().target,
                Some(((mark * window.scale_factor()).ceil() as u32).max(1)),
            )
        })
        .unwrap();
    assert_eq!(dual_view, View::Dual);
    assert_eq!(dual_target, want_dual);

    handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::Columns, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.list
                .borrow_mut()
                .set_typeface(Typeface::omarchy_default().at_base(18));
            if let Some(columns) = host.columns.as_mut() {
                columns.entering = false;
            }
        })
        .unwrap();
    step(cx, handle);
    let (cols_view, cols_target, want_cols, list_target) = handle
        .update(cx, |shell, window, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let scale = window.scale_factor();
            // Columns never narrow the slot as Dual does, which the undrawn list still remembers here.
            let metrics = crate::list::Metrics::for_typeface(&host.list.borrow().typeface);
            let side = crate::columns::geometry::picture_box(&metrics, host.columns_rows().1).2;
            let slot = metrics.slot;
            (
                shell.shown_view(),
                pictures(shell).map.borrow().target,
                Some(((side * scale).ceil() as u32).max(1)),
                Some(((slot * scale).ceil() as u32).max(1)),
            )
        })
        .unwrap();
    assert_eq!(cols_view, View::Columns);
    assert_eq!(cols_target, want_cols);
    assert_eq!(cols_target, list_target, "one slot in both views");
}

#[gpui::test]
fn corrupt_cache_file_on_hidpi_upgrade_forgets_slot_and_reasks(cx: &mut TestAppContext) {
    let dir = Sandbox::new("hidpi-corrupt");
    let raw = [60u8, 120, 90, 255].repeat(256 * 256);
    let big = dir.0.join("corrupt.png");
    let write_stamped = |path: &Path| {
        let mut enc = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 256, 256);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.add_text_chunk("Thumb::MTime".into(), "1700000000".into())
            .unwrap();
        enc.write_header().unwrap().write_image_data(&raw).unwrap();
    };
    write_stamped(&big);
    let big_str = big.to_string_lossy().into_owned();
    let (handle, mut lines) = open(cx, View::List);
    {
        let visual = VisualTestContext::from_window(handle.into(), cx);
        visual.simulate_scale_factor_change(1.);
    }
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &big_str));
    cx.run_until_parked();
    step(cx, handle);

    // Keep IHDR and Thumb::MTime intact, truncating pixel data inside IDAT.
    let valid_bytes = std::fs::read(&big).unwrap();
    let idat_at = valid_bytes
        .windows(4)
        .position(|w| w == b"IDAT")
        .expect("IDAT chunk");
    std::fs::write(&big, &valid_bytes[..idat_at + 12]).unwrap();
    assert!(decode_png(&big, None).is_none());

    {
        let visual = VisualTestContext::from_window(handle.into(), cx);
        visual.simulate_scale_factor_change(2.);
    }
    step(cx, handle);
    cx.run_until_parked();
    step(cx, handle);
    let (has_slot, own, retired) = handle
        .update(cx, |shell, _, _| {
            let pics = pictures(shell);
            let map = pics.map.borrow();
            (
                map.slots.contains_key(&0),
                pics.own_pixels(0),
                map.counters.retired,
            )
        })
        .unwrap();
    assert!(!has_slot && !own && retired >= 1);

    while lines().is_some() {}
    cx.executor().advance_clock(Duration::from_millis(130));
    cx.run_until_parked();
    step(cx, handle);
    let sent: Vec<String> = std::iter::from_fn(&mut lines).collect();
    assert!(sent
        .iter()
        .any(|l| l == r#"{"c":"thumb","rows":[0],"cacheOnly":false,"refresh":true}"#));

    // After backend regeneration, the refreshed PNG decodes cleanly and restores the 2x slot.
    write_stamped(&big);
    assert!(decode_png(&big, None).is_some());
    deliver(cx, handle, &thumbed(0, &big_str));
    cx.run_until_parked();
    step(cx, handle);
    let s2 = slot_px(cx, handle);
    let recovered = handle
        .update(cx, |shell, _, _| {
            match pictures(shell).map.borrow().slots.get(&0) {
                Some(Slot::Ready { picture, .. }) => Some(picture.decoded()),
                _ => None,
            }
        })
        .unwrap();
    assert_eq!(recovered, Some((s2, s2)));
}
