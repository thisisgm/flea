//! The Quick Look video decoder sizes to the card's device pixels.
use super::*;
use crate::g2::{doc_preview::render::Reply, media_preview::view::placed};
use flea::ui_logic_media_preview::picture::decode_size;
use gpui::{Bounds, Pixels, RenderImage};
use std::sync::Arc;

#[gpui::test]
fn preview_quality_look_video_decoder_takes_the_card_device_pixels(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    cx.simulate_scale_factor_change(1.5);
    open_kind(&shell, &mut cx, "clip.mp4");
    assert!(script.feeds.borrow()[0].event(Event::Loaded {
        video: true,
        duration_ms: 20_000,
    }));
    draw(&mut cx);
    let View::Media(media) = mounted_view(&shell, &mut cx) else {
        panic!("a video is mounted")
    };
    let decoder = media.player.read_with(&cx, |player, _| {
        player
            .subject
            .as_ref()
            .map(|subject| (subject.box_w, subject.box_h))
    });
    let card = cx.update(|window, cx| {
        let viewport = window.viewport_size();
        shell
            .read(cx)
            .quick_look
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .card(viewport)
    });
    let strip = f64::from(crate::g2::media_preview::ink::size::STRIP);
    let want = (
        ((f64::from(card.size.width) - 2.) * 1.5) as u32,
        ((f64::from(card.size.height) - 2. - strip) * 1.5) as u32,
    );
    assert_eq!(
        Some((
            script.starts.borrow()[0].box_w,
            script.starts.borrow()[0].box_h
        )),
        Some(want),
        "the decoder starts at card size"
    );
    assert!(!script
        .commands
        .borrow()
        .iter()
        .any(|c| matches!(c, flea::ui_logic_media_preview::frame::Command::Resize(..))));
    assert_eq!(
        decoder,
        Some(want),
        "the decoder box is the card inside its border and above its strip, in device pixels"
    );
    close(&shell, &mut cx);
}

fn blank((width, height): (u32, u32)) -> Arc<RenderImage> {
    let bytes = vec![255; width as usize * height as usize * 4];
    Arc::new(RenderImage::from_bgra(width, height, bytes).unwrap())
}

fn decoder_box(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (u32, u32) {
    let View::Media(media) = mounted_view(shell, cx) else {
        panic!("a video is mounted")
    };
    media.player.read_with(cx, |player, _| {
        let subject = player.subject.as_ref().unwrap();
        (subject.box_w, subject.box_h)
    })
}

/// The painted slot and picture in device pixels, from the bounds the painter itself recorded.
fn painted(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    scale: f32,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let View::Media(media) = mounted_view(shell, cx) else {
        panic!("a video is mounted")
    };
    let slot = media.caches.view.borrow().video_bounds.unwrap();
    let picture = media.player.read_with(cx, |player, _| {
        placed(player.frame.as_ref().unwrap(), slot, scale)
    });
    let device = |bounds: Bounds<Pixels>| bounds.map(|side| side * scale);
    (device(slot), device(picture))
}

fn quality(decoded: (u32, u32), requested: (u32, u32), refined: bool) -> String {
    format!(
        r#""decoded":[{},{}],"requested":[{},{}],"refined":{refined}"#,
        decoded.0, decoded.1, requested.0, requested.1
    )
}

#[gpui::test]
fn preview_quality_look_video_paints_each_decoded_pixel_once(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    open_kind(&shell, &mut cx, "clip.mp4");
    assert!(script.feeds.borrow()[0].event(Event::Loaded {
        video: true,
        duration_ms: 20_000,
    }));
    for scale in [1., 1.25, 1.5, 2.] {
        cx.simulate_scale_factor_change(scale);
        draw(&mut cx);
        let room = decoder_box(&shell, &mut cx);
        for clip in [(1920, 1080), (1999, 1333), (1081, 1921)] {
            let decoded = decode_size(clip.0, clip.1, room.0, room.1);
            assert!(decoded.0 <= room.0 && decoded.1 <= room.1);
            assert!(script.feeds.borrow()[0].frame(blank(decoded)));
            draw(&mut cx);
            let (slot, picture) = painted(&shell, &mut cx, scale);
            let case = format!("{clip:?} at {scale}: {decoded:?} in {slot:?} at {picture:?}");
            for (drawn, want) in [
                (picture.size.width, decoded.0),
                (picture.size.height, decoded.1),
            ] {
                assert!((f32::from(drawn) - want as f32).abs() < 0.01, "{case}");
            }
            for edge in [picture.origin.x, picture.origin.y] {
                let edge = f32::from(edge);
                assert!((edge - edge.round()).abs() < 0.01, "{case}");
            }
            assert!(
                picture.left() >= slot.left() - gpui::px(0.51)
                    && picture.top() >= slot.top() - gpui::px(0.51)
                    && picture.right() <= slot.right() + gpui::px(0.51)
                    && picture.bottom() <= slot.bottom() + gpui::px(0.51),
                "{case}"
            );
            let read = read(&shell, &mut cx, "previewQuality", &[]);
            assert!(read.contains(&quality(decoded, decoded, true)), "{read}");
        }
    }
    // A clip smaller than the card keeps its own pixels and scales up to the card.
    assert!(script.feeds.borrow()[0].frame(blank((320, 240))));
    draw(&mut cx);
    let (slot, picture) = painted(&shell, &mut cx, 2.);
    assert!((picture.size.height - slot.size.height).abs() < gpui::px(0.01));
    let read = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(
        read.contains(&quality((320, 240), (320, 240), true)),
        "{read}"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn preview_quality_look_video_reports_a_pending_resize(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    cx.simulate_scale_factor_change(1.);
    open_kind(&shell, &mut cx, "clip.mp4");
    assert!(script.feeds.borrow()[0].event(Event::Loaded {
        video: true,
        duration_ms: 20_000,
    }));
    assert!(script.feeds.borrow()[0].event(Event::Source {
        width: 1920,
        height: 1080,
    }));
    draw(&mut cx);
    let room = decoder_box(&shell, &mut cx);
    let small = decode_size(1920, 1080, room.0, room.1);
    let waiting = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(
        waiting.contains(&quality((0, 0), small, false)),
        "no frame yet: {waiting}"
    );
    assert!(script.feeds.borrow()[0].frame(blank(small)));
    draw(&mut cx);
    cx.simulate_scale_factor_change(2.);
    draw(&mut cx);
    let room = decoder_box(&shell, &mut cx);
    let large = decode_size(1920, 1080, room.0, room.1);
    assert!(large.0 > small.0);
    let pending = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(pending.contains(&quality(small, large, false)), "{pending}");
    // An old-size frame already in flight before resize must not mark the grown box refined.
    assert!(script.feeds.borrow()[0].frame(blank(small)));
    draw(&mut cx);
    let stale = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(stale.contains(&quality(small, large, false)), "{stale}");
    assert!(script.feeds.borrow()[0].frame(blank(large)));
    draw(&mut cx);
    let settled = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(settled.contains(&quality(large, large, true)), "{settled}");
    // A clip smaller than the box reports its natural size across resizes, never an enlarged box guess.
    assert!(script.feeds.borrow()[0].event(Event::Source {
        width: 320,
        height: 240,
    }));
    assert!(script.feeds.borrow()[0].frame(blank((320, 240))));
    draw(&mut cx);
    cx.simulate_scale_factor_change(1.);
    draw(&mut cx);
    cx.simulate_scale_factor_change(2.);
    draw(&mut cx);
    let tiny = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(
        tiny.contains(&quality((320, 240), (320, 240), true)),
        "{tiny}"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn preview_quality_look_pdf_reports_its_page_raster(cx: &mut TestAppContext) {
    const DOC: u64 = 9_999;
    let (shell, mut cx, _requests, _script) = mounted(cx);
    open_kind(&shell, &mut cx, "book.pdf");
    let View::Pdf(pdf) = mounted_view(&shell, &mut cx) else {
        panic!("PDF view")
    };
    pdf.update(&mut cx, |pdf, cx| {
        pdf.surface.doc = Some(DOC);
        pdf.surface.open_failed = None;
        pdf.surface.sizes = vec![(612., 792.)];
        cx.notify();
    });
    cx.simulate_scale_factor_change(2.);
    draw(&mut cx);
    let width = pdf.read_with(&cx, |pdf, _| pdf.surface.render_width);
    assert!(width > 0);
    let want = (width, (f64::from(width) * 792. / 612.).round() as u32);
    let pending = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(pending.contains(&quality((0, 0), want, false)), "{pending}");
    pdf.update(&mut cx, |pdf, _| {
        pdf.surface.reply(
            Reply::Rendered {
                doc: DOC,
                page: 0,
                width,
                image: blank(want),
                took: std::time::Duration::ZERO,
            },
            1,
        );
    });
    let settled = read(&shell, &mut cx, "previewQuality", &[]);
    assert!(settled.contains(&quality(want, want, true)), "{settled}");
    close(&shell, &mut cx);
}
