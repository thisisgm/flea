use super::*;
use crate::g2::quick_look_overlay::ResolvedBackdrop;

#[gpui::test]
fn quick_look_backdrop_probes_streamed_frames_before_caching_and_keeps_them_on_zoom(
    cx: &mut TestAppContext,
) {
    let root = Root::new();
    let path = root.0.join("ink.gif");
    {
        let mut gif = image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
        for index in 0..4 {
            let frame = image::RgbaImage::from_fn(640, 480, |x, y| {
                let ink = index == 3 && (160..480).contains(&x) && (120..360).contains(&y);
                image::Rgba([0, 0, 0, if ink { 255 } else { 0 }])
            });
            gif.encode_frame(image::Frame::new(frame)).unwrap();
        }
    }
    let (view, mut cx) = start(cx, 320., 240.);
    let theme = dark_theme();
    let matte = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.resolved_backdrop_for_test(&theme))
    };
    let first_paint = std::rc::Rc::new(std::cell::RefCell::new(None));
    let capture = first_paint.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |view, event, cx| {
            if matches!(event, Event::PictureReady) {
                let look = view.read(cx);
                let image = look.svg_raster().unwrap();
                capture.replace(Some((image, look.resolved_backdrop_for_test(&theme))));
            }
        })
    });
    open(&mut cx, &view, &path, (640., 480.), false);
    let (lead, lead_matte) = await_value(&mut cx, |_| first_paint.borrow_mut().take());
    assert_eq!(lead.frame_count(), 1);
    assert_eq!(lead_matte, ResolvedBackdrop::Checker);
    let await_full = |cx: &mut VisualTestContext, previous| {
        await_value(cx, |cx| {
            view.read_with(cx, |look, _| {
                look.svg_raster()
                    .filter(|image| image.id != previous && image.frame_count() == 4)
            })
        })
    };
    let full = await_full(&mut cx, lead.id);
    assert_eq!(matte(&mut cx), ResolvedBackdrop::Light);

    view.update(&mut cx, |look, cx| {
        look.action("zoomIn", cx);
    });
    let zoomed = await_full(&mut cx, full.id);
    assert_eq!(matte(&mut cx), ResolvedBackdrop::Light);
    assert!(view.read_with(&cx, |look, _| look.raster_cache.contains(&zoomed)));
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn quick_look_backdrop_reuses_the_profile_when_zoom_redecodes(cx: &mut TestAppContext) {
    use std::sync::atomic::AtomicUsize;

    let root = Root::new();
    let path = root.0.join("ink.svg");
    std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).unwrap();
    let (view, mut cx) = start(cx, 900., 700.);
    let calls = AtomicUsize::new(0);
    view.update(&mut cx, |look, _| {
        look.set_svg_raster(Arc::new(move |_, (w, h)| {
            let ink = if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                0
            } else {
                255
            };
            let mut pixels = vec![0; w as usize * h as usize * 4];
            for y in 0..h as usize {
                let start = (y * w as usize + w as usize / 2) * 4;
                pixels[start..start + 4].copy_from_slice(&[ink, ink, ink, 255]);
            }
            Ok(Arc::new(RenderImage::from_bgra(w, h, pixels).unwrap()))
        }));
    });
    open(&mut cx, &view, &path, (400., 300.), false);
    let first = await_raster(&mut cx, &view);
    let look = dark_theme();
    assert_eq!(
        view.read_with(&cx, |view, _| view.resolved_backdrop_for_test(&look)),
        ResolvedBackdrop::Light,
    );
    view.update(&mut cx, |look, cx| {
        look.action("zoomIn", cx);
    });
    let next = await_value(&mut cx, |cx| {
        view.read_with(cx, |look, _| look.svg_raster())
            .filter(|image| image.id != first.id)
    });
    assert!(next
        .as_bytes(0)
        .unwrap()
        .as_chunks::<4>()
        .0
        .contains(&[255; 4]));
    assert_eq!(
        view.read_with(&cx, |view, _| view.resolved_backdrop_for_test(&look)),
        ResolvedBackdrop::Light,
    );
}
