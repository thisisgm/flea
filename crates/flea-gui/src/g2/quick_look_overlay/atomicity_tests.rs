use super::super::photo_tests::Root;
use super::*;
use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};
use std::time::{Duration, Instant};

const PREFETCH_TIMER_MARGIN: Duration = Duration::from_millis(5);

pub(super) fn draw_without_identity_reads(cx: &mut VisualTestContext) {
    use crate::preview_quality::reuse::IDENTITY_READS;
    cx.update(|window, cx| {
        let before = IDENTITY_READS.get();
        window.refresh();
        window.draw(cx);
        assert_eq!(
            IDENTITY_READS.get(),
            before,
            "paint performed a filesystem identity read"
        );
    });
}

fn await_value<T>(
    cx: &mut VisualTestContext,
    mut value: impl FnMut(&mut VisualTestContext) -> Option<T>,
) -> T {
    let started = Instant::now();
    loop {
        draw_without_identity_reads(cx);
        cx.run_until_parked();
        if let Some(value) = value(cx) {
            return value;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "picture did not land"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open(
    cx: &mut VisualTestContext,
    look: &Entity<QuickLook>,
    path: &Path,
    (w, h): (f64, f64),
    link: bool,
) {
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    look.update(cx, |look, cx| {
        let path = path.to_owned();
        let body = if link {
            let target = std::fs::read_link(&path).unwrap();
            Body::Link {
                path,
                w,
                h,
                target: target.file_name().unwrap().to_str().unwrap().into(),
            }
        } else {
            Body::Image { path, w, h }
        };
        let before = crate::preview_quality::reuse::IDENTITY_READS.get();
        look.open(
            Subject {
                name,
                hidden: false,
                icon: "image-png".into(),
                mode: 0o100644,
                state: State::Image,
                shape: Shape {
                    kind: State::Image,
                    known: true,
                    w,
                    h,
                    orient: 1,
                },
                body,
            },
            false,
            cx,
        );
        assert_eq!(crate::preview_quality::reuse::IDENTITY_READS.get(), before);
    });
}

fn start(cx: &mut TestAppContext, w: f32, h: f32) -> (Entity<QuickLook>, VisualTestContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_resize(size(px(w), px(h)));
    (look, cx)
}

fn await_raster(cx: &mut VisualTestContext, look: &Entity<QuickLook>) -> Arc<RenderImage> {
    await_value(cx, |cx| look.read_with(cx, |look, _| look.svg_raster()))
}

fn prefetch(cx: &mut VisualTestContext, look: &Entity<QuickLook>, paths: Vec<PathBuf>) {
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.prefetch(
                paths,
                window.viewport_size(),
                window.scale_factor().into(),
                cx,
            );
        });
    });
    cx.run_until_parked();
    cx.advance_clock(PREFETCH_TIMER_MARGIN);
}

fn await_key(
    cx: &mut VisualTestContext,
    look: &Entity<QuickLook>,
    path: &Path,
) -> Arc<RenderImage> {
    let key = cache::Key::read(path, (16, 16)).unwrap();
    await_value(cx, |cx| {
        look.update(cx, |look, _| {
            look.raster_cache.get(&key).map(|(image, _)| image)
        })
    })
}

#[gpui::test]
fn quick_look_session_reuses_current_rasters_and_rejects_stale_files_without_stat_in_paint(
    cx: &mut TestAppContext,
) {
    let root = Root::new();
    let a = root.0.join("large.png");
    let b = root.0.join("small.png");
    image::RgbImage::new(1920, 1200).save(&a).unwrap();
    image::RgbImage::new(16, 16).save(&b).unwrap();
    let (look, mut cx) = start(cx, 2700., 1600.);
    open(&mut cx, &look, &a, (1920., 1200.), false);
    let first = await_raster(&mut cx, &look);
    assert!(first.as_bytes(0).unwrap().len() > 8 << 20);
    let decodes = crate::preview_quality::reuse::decodes(&a);

    prefetch(&mut cx, &look, vec![b.clone()]);
    let prefetched = await_key(&mut cx, &look, &b);
    open(&mut cx, &look, &b, (16., 16.), false);
    assert!(Arc::ptr_eq(&prefetched, &await_raster(&mut cx, &look)));
    open(&mut cx, &look, &a, (1920., 1200.), false);
    assert!(Arc::ptr_eq(&first, &await_raster(&mut cx, &look)));
    assert_eq!(crate::preview_quality::reuse::decodes(&a), decodes);

    let replacement = root.0.join("replacement.png");
    image::RgbImage::from_pixel(16, 16, image::Rgb([188, 21, 79]))
        .save(&replacement)
        .unwrap();
    std::fs::rename(replacement, &b).unwrap();
    open(&mut cx, &look, &b, (16., 16.), false);
    let fresh = await_raster(&mut cx, &look);
    assert!(!Arc::ptr_eq(&fresh, &prefetched));
    assert_eq!(&fresh.as_bytes(0).unwrap()[..4], &[79, 21, 188, 255]);
    look.update(&mut cx, |look, cx| {
        assert!(look.revealed && look.held.is_none());
        look.close(cx);
        assert!(!look.raster_cache.keys().is_empty());
    });
    open(&mut cx, &look, &b, (0., 0.), false);
    assert!(Arc::ptr_eq(&fresh, &await_raster(&mut cx, &look)));
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn quick_look_thin_picture_and_symlink_replace_the_held_card_after_waiting(
    cx: &mut TestAppContext,
) {
    let root = Root::new();
    let from = root.0.join("from.png");
    let wide = root.0.join("wide.png");
    let tall = root.0.join("portrait.png");
    let wide_link = root.0.join("wide-link.png");
    let tall_link = root.0.join("tall-link.png");
    image::RgbImage::new(16, 16).save(&from).unwrap();
    image::RgbImage::new(4096, 1).save(&wide).unwrap();
    image::RgbImage::new(1, 4096).save(&tall).unwrap();
    std::os::unix::fs::symlink(&wide, &wide_link).unwrap();
    std::os::unix::fs::symlink(&tall, &tall_link).unwrap();
    for scale in [1., 2.] {
        let (look, mut cx) = start(cx, 1200., 760.);
        cx.simulate_scale_factor_change(scale);
        let minimum = px(scale.recip());
        open(&mut cx, &look, &from, (16., 16.), false);
        let mut previous = await_raster(&mut cx, &look);
        for (path, dims, linked) in [
            (&wide, (4096., 1.), false),
            (&tall, (1., 4096.), false),
            (&wide_link, (4096., 1.), true),
            (&tall_link, (1., 4096.), true),
        ] {
            look.update(&mut cx, |look, _| look.manual_raster = true);
            open(&mut cx, &look, path, dims, linked);
            draw_without_identity_reads(&mut cx);
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(
                crate::feedback::delay::SHOW_AFTER_MS + 1,
            ));
            draw_without_identity_reads(&mut cx);
            look.read_with(&cx, |look, cx| {
                assert!(look.waiting_due && look.waiting(cx));
                assert!(look.raster_in_flight, "thin picture must request a raster");
                assert!(
                    look.held_raster().is_none(),
                    "the waiting ground retires the held picture"
                );
            });
            look.update(&mut cx, |look, cx| {
                look.manual_raster = false;
                look.retire_svg(cx);
            });
            let next = await_raster(&mut cx, &look);
            let size = next.size(0);
            if dims.0 < dims.1 {
                assert_eq!(size.width.0, 1);
                assert!(size.height.0 > 1);
            } else {
                assert_eq!(size.height.0, 1);
                assert!(size.width.0 > 1);
            }
            // The waiting card just drew, so the picture takes its place once the card's minimum is over.
            cx.advance_clock(Duration::from_millis(crate::pane::swap::MIN_SHOW_MS));
            cx.run_until_parked_with_frame();
            draw_without_identity_reads(&mut cx);
            assert!(cx.debug_bounds("pv1-card-held").is_none());
            assert!(cx.debug_bounds("pv1-card").is_some());
            let picture = cx.debug_bounds("pv1-picture").unwrap();
            let surface = cx.debug_bounds("pv1-surface").unwrap();
            let thin_axis = if dims.0 < dims.1 {
                picture.size.width
            } else {
                picture.size.height
            };
            assert_eq!(thin_axis, minimum, "{path:?} at {scale}x");
            let overlap = picture.intersect(&surface).size;
            assert!(
                overlap.width >= minimum && overlap.height >= minimum,
                "{path:?} draws {picture:?} inside {surface:?} at {scale}x"
            );
            assert!(!Arc::ptr_eq(&previous, &next));
            previous = next;
        }
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn prefetch_skips_animation_suffixes_in_exact_byte_names() {
    for raw in [b"img\xff.gif".as_slice(), b"img\xff.webp", b"img\xff.apng"] {
        let name = flea::bytename::name_text(raw);
        assert!(!super::prefetch_name(&name), "{name:?}");
    }
    assert!(super::prefetch_name(&flea::bytename::name_text(
        b"img\xff.png"
    )));
}

#[gpui::test]
fn quick_look_prefetch_refuses_an_oversized_animation_even_with_a_still_suffix(
    cx: &mut TestAppContext,
) {
    let root = Root::new();
    let still = root.0.join("still.png");
    let anchor = root.0.join("anchor.png");
    let animation = root.0.join("animation.png");
    image::RgbImage::new(16, 16).save(&still).unwrap();
    std::fs::copy(&still, &anchor).unwrap();
    let mut bytes = Vec::new();
    let frames = 17;
    {
        let mut gif = image::codecs::gif::GifEncoder::new(&mut bytes);
        for _ in 0..frames {
            gif.encode_frame(image::Frame::new(image::RgbaImage::new(1, 1)))
                .unwrap();
        }
    }
    // The tiny GIFs composite onto a 1024x1024 screen, yielding 68 MiB at native size.
    bytes[6..8].copy_from_slice(&1024u16.to_le_bytes());
    bytes[8..10].copy_from_slice(&1024u16.to_le_bytes());
    std::fs::write(&animation, bytes).unwrap();
    for name in [
        "neighbor.GIF",
        "neighbor.webp",
        "neighbor.APNG",
        "neighbor.nef",
    ] {
        assert!(!super::super::prefetch_name(name));
    }
    assert!(super::super::prefetch_name("neighbor.png"));

    let (look, mut cx) = start(cx, 2700., 1600.);
    open(&mut cx, &look, &anchor, (16., 16.), false);
    await_raster(&mut cx, &look);
    prefetch(&mut cx, &look, vec![animation.clone(), still.clone()]);
    await_key(&mut cx, &look, &still);
    assert_eq!(crate::preview_quality::reuse::decodes(&animation), 0);
    let key = cache::Key::read(&animation, (1024, 1024)).unwrap();
    assert!(look
        .update(&mut cx, |look, _| look
            .raster_cache
            .get(&key)
            .map(|(image, _)| image))
        .is_none());

    cx.simulate_resize(size(px(160.), px(120.)));
    open(&mut cx, &look, &animation, (1024., 1024.), false);
    let pixels = await_raster(&mut cx, &look);
    assert_eq!(pixels.frame_count(), frames);
    cx.update(|window, _| window.remove_window());
}

fn dark_theme() -> super::super::look::Look {
    super::super::look::Look::of_text(
        &gpui::TextStyle::default(),
        crate::palette::Theme::from_text("background='#121212'"),
    )
}

#[gpui::test]
fn quick_look_backdrop_reprofiles_a_same_path_svg_replacement(cx: &mut TestAppContext) {
    use super::super::ResolvedBackdrop;

    let root = Root::new();
    let path = root.0.join("ink.svg");
    let replacement = root.0.join("replacement.svg");
    let svg = |ink| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300"><rect x="120" y="80" width="160" height="140" fill="{ink}"/></svg>"#
        )
    };
    std::fs::write(&path, svg("black")).unwrap();
    let (view, mut cx) = start(cx, 900., 700.);
    open(&mut cx, &view, &path, (400., 300.), false);
    let first = await_raster(&mut cx, &view);
    let theme = dark_theme();
    let matte = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.resolved_backdrop_for_test(&theme))
    };
    assert_eq!(matte(&mut cx), ResolvedBackdrop::Light);

    std::fs::write(&replacement, svg("white")).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    view.update(&mut cx, |look, cx| {
        look.action("zoomIn", cx);
    });
    let next = await_value(&mut cx, |cx| {
        view.read_with(cx, |look, _| look.svg_raster())
            .filter(|image| image.id != first.id)
    });
    assert_ne!(next.size(0), first.size(0));
    assert!(next
        .as_bytes(0)
        .unwrap()
        .as_chunks::<4>()
        .0
        .contains(&[255; 4]));
    assert_eq!(matte(&mut cx), ResolvedBackdrop::Theme);
    cx.update(|window, _| window.remove_window());
}

#[path = "backdrop_atomicity_tests.rs"]
mod backdrop_atomicity_tests;

#[gpui::test]
fn warm_reopen_refits_the_raster_after_a_window_resize(cx: &mut TestAppContext) {
    let root = Root::new();
    let path = root.0.join("wide.png");
    image::RgbImage::new(1920, 1200).save(&path).unwrap();
    let (look, mut cx) = start(cx, 600., 450.);
    open(&mut cx, &look, &path, (1920., 1200.), false);
    let small = await_raster(&mut cx, &look);
    let small_bytes = small.as_bytes(0).unwrap().len();
    look.update(&mut cx, |look, cx| look.close(cx));
    cx.simulate_scale_factor_change(1.5);
    cx.simulate_resize(size(px(1700.), px(1200.)));
    open(&mut cx, &look, &path, (0., 0.), false);
    let large = await_value(&mut cx, |cx| {
        look.read_with(cx, |look, _| {
            look.svg_raster()
                .filter(|image| image.as_bytes(0).unwrap().len() > small_bytes)
        })
    });
    assert!(!Arc::ptr_eq(&small, &large));
    assert_eq!(look.read_with(&cx, |look, _| look.device_scale), 1.5);
    cx.update(|window, _| window.remove_window());
}

#[path = "atomicity_key_tests.rs"]
mod key_tests;
#[path = "waiting_step_tests.rs"]
mod waiting_step;
