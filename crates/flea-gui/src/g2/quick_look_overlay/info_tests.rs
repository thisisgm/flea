use super::super::{Body, QuickLook, Subject};
use flea::{
    jsondoc,
    ui_logic_preview_core::{kinds::State, quick_info::Info, rect::Shape},
};
use gpui::{
    px, size, AppContext, Entity, Modifiers, MouseButton, RenderImage, TestAppContext,
    VisualTestContext,
};
use std::sync::Arc;

fn picture(look: &Entity<QuickLook>, cx: &mut VisualTestContext, w: u32, h: u32) {
    let (width, height) = (f64::from(w), f64::from(h));
    look.update(cx, |look, cx| {
        look.manual_raster = true;
        look.open(
            Subject {
                name: "Sample.png".into(),
                hidden: false,
                icon: "image-png".into(),
                mode: 0o100644,
                state: State::Image,
                shape: Shape {
                    kind: State::Image,
                    known: true,
                    w: width,
                    h: height,
                    orient: 1,
                },
                body: Body::Image {
                    path: "/info/sample.png".into(),
                    w: width,
                    h: height,
                },
            },
            true,
            cx,
        );
        look.set_info_facts(Some(Info {
            size: 246,
            modified: 1_700_000_000,
            kind: "PNG image".into(),
        }));
    });
    draw(cx);
    look.update(cx, |look, cx| {
        let image = crate::image_frame::still(image::RgbaImage::new(w, h));
        let profile = super::super::backdrop::analyze(&image);
        look.land_raster(Arc::new(image), profile, true, None, cx);
    });
    draw(cx);
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn toggle(look: &Entity<QuickLook>, cx: &mut VisualTestContext) {
    look.update(cx, |look, cx| {
        look.action("quickLookInfo", cx);
    });
    draw(cx);
}

fn check_picture_facts(cx: &mut VisualTestContext, w: u32, h: u32) {
    let a11y = cx.update(|window, _| window.debug_a11y_tree_json().expect("accessible facts"));
    let (w, h) = (separated(w), separated(h));
    for fact in ["Size: 246 B", "Modified: ", &format!("Pixels: {w} × {h}")] {
        assert!(a11y.contains(fact), "{a11y}");
    }
}

fn separated(number: u32) -> String {
    if number < 1000 {
        number.to_string()
    } else {
        format!("{},{:03}", number / 1000, number % 1000)
    }
}

#[gpui::test]
fn round2_expanded_barless_info_eats_ground_clicks_with_chip_clearance(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_resize(size(px(1280.), px(800.)));
    picture(&look, &mut cx, 300, 660);
    look.update(&mut cx, |look, cx| look.set_expanded(true, cx));
    picture(&look, &mut cx, 300, 660);
    toggle(&look, &mut cx);
    let chip = cx.debug_bounds("pv1-close").expect("floating close chip");
    let info = cx
        .debug_bounds("pv1-info")
        .expect("info in the empty ground");
    cx.simulate_mouse_down(info.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(info.center(), MouseButton::Left, Modifiers::none());
    draw(&mut cx);
    assert!(
        look.read_with(&cx, |look, _| look.is_open()),
        "clicking the info panel closed Quick Look"
    );
    assert!(
        info.top() >= chip.bottom() + px(10.),
        "close chip needs a full inset of clearance"
    );
    cx.update(|window, _| window.remove_window());
}

fn round3_picture_layout(cx: &mut TestAppContext, image: (u32, u32), inside_at_default: bool) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_scale_factor_change(2.);
    let settings = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).expect("name bar");
    for (w, h, text, inside) in [
        (1280., 800., 14, inside_at_default),
        (560., 720., 20, false),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|_, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(text));
        });
        look.update(&mut cx, |look, cx| {
            look.apply_preview_settings(&settings, cx)
        });
        picture(&look, &mut cx, image.0, image.1);
        toggle(&look, &mut cx);
        let card = cx.debug_bounds("pv1-card").expect("picture card");
        let info = cx.debug_bounds("pv1-info").expect("picture info");
        let inset = look.read_with(&cx, |look, _| look.scale.px(10.));
        let label = format!("{image:?} at {w}x{h} text {text}: {info:?}, {card:?}");
        if inside {
            assert!(info.bottom() < card.bottom(), "{label}");
            assert_eq!(info.left() - card.left(), inset, "{label}");
            assert_eq!(card.right() - info.right(), inset, "{label}");
        } else {
            assert!(info.top() >= card.bottom(), "{label}");
            assert!(
                f32::from(info.center().x - card.center().x).abs() <= 0.5,
                "{label}"
            );
            assert!(
                info.left() >= inset && info.right() <= px(w) - inset,
                "{label}"
            );
        }
        toggle(&look, &mut cx);
    }
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round3_square_info_is_inset_or_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (300, 300), true);
}

#[gpui::test]
fn round3_small_info_is_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (64, 64), false);
}

#[gpui::test]
fn round3_icon_info_is_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (256, 256), false);
}

#[gpui::test]
fn round3_wide_info_stays_clear_of_the_picture_border(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (2400, 300), false);
}

#[gpui::test]
fn round3_portrait_info_is_inset_or_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (180, 700), true);
}

#[gpui::test]
fn round4_info_keeps_barless_portrait_facts_readable(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_accessibility_activation();
    cx.simulate_scale_factor_change(2.);
    let mut narrow = Vec::new();
    for (w, h, text) in [(1280., 800., 14), (560., 720., 20)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|_, cx| cx.set_global(crate::list::Typeface::omarchy_default().at_base(text)));
        for (iw, ih) in [(100, 2000), (1080, 8000), (800, 3200), (1170, 2532)] {
            picture(&look, &mut cx, iw, ih);
            let card = cx.debug_bounds("pv1-card").expect("picture card");
            let raster = cx.debug_bounds("pv1-picture").expect("picture raster");
            assert!(cx.debug_bounds("pv1-bar").is_none(), "default name bar");
            assert!(cx.debug_bounds("pv1-close").is_none(), "default expansion");
            toggle(&look, &mut cx);
            let info = cx.debug_bounds("pv1-info").expect("picture info");
            let (width, inset) =
                look.read_with(&cx, |look, _| (look.scale.px(280.), look.scale.px(10.)));
            let case = format!("{iw}x{ih} at {w}x{h} text {text}: {info:?}, {card:?}");
            if f32::from(info.size.width - width).abs() > 0.5 {
                narrow.push(case.clone());
            } else if width + inset * 2. > card.size.width {
                let shift = f32::from(info.center().x - card.center().x);
                assert!(shift.abs() <= 0.5, "{case}");
            }
            assert!(info.left() >= px(0.) && info.top() >= px(0.), "{case}");
            assert!(info.right() <= px(w) && info.bottom() <= px(h), "{case}");
            assert_eq!(cx.debug_bounds("pv1-card"), Some(card));
            assert_eq!(cx.debug_bounds("pv1-picture"), Some(raster));
            check_picture_facts(&mut cx, iw, ih);
            toggle(&look, &mut cx);
        }
    }
    assert!(
        narrow.is_empty(),
        "portrait facts need the full panel width: {narrow:#?}"
    );
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round5_info_clears_paused_portrait_video_controls(cx: &mut TestAppContext) {
    use super::super::doc::{Doc, Media, View};
    use crate::g2::media_preview::{
        ink::size::STRIP,
        player::{MediaPlayer, Subject as MediaSubject},
        sandbox::Sandbox,
        sound::MediaSound,
        surface::Caches,
    };
    use flea::ui_logic_media_preview::player::{Media as LoadState, Playback};
    use gpui::{point, Bounds};
    use std::rc::Rc;

    cx.update(|cx| {
        cx.set_reduce_motion(true);
        MediaSound::install(50, None, cx);
    });
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_scale_factor_change(2.);
    cx.simulate_resize(size(px(560.), px(720.)));
    let caches = Caches::default();
    let player = cx.update(|_, cx| {
        cx.set_global(crate::list::Typeface::omarchy_default().at_base(20));
        cx.new(|cx| {
            let path = "/info/clip.mp4".into();
            let backend = Rc::new(Sandbox::current().expect("media sandbox"));
            let mut player = MediaPlayer::new(backend, None, cx);
            player.subject = Some(MediaSubject {
                path,
                video: true,
                box_w: 1,
                box_h: 1,
                autoplay: false,
            });
            player.state.playback = Playback::Paused;
            player.state.media = LoadState::Loaded;
            player.state.has_video = true;
            player.duration = 10_000;
            player.frame = Some(Arc::new(
                RenderImage::from_bgra(9, 16, vec![255; 9 * 16 * 4]).expect("portrait frame"),
            ));
            player
        })
    });
    let settings = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).expect("name bar");
    look.update(&mut cx, |look, cx| {
        look.apply_preview_settings(&settings, cx);
        look.open(
            Subject {
                name: "Clip.mp4".into(),
                hidden: false,
                icon: "video-mp4".into(),
                mode: 0o100644,
                state: State::Video,
                shape: Shape::unknown(State::Video),
                body: Body::Doc(Doc {
                    view: View::Media(Media {
                        player: player.clone(),
                        known: Default::default(),
                        caches: caches.clone(),
                        typeface: crate::list::Typeface::omarchy_default().at_base(20),
                        video: true,
                        poster: None,
                    }),
                    path: "/info/clip.mp4".into(),
                    page: 0,
                }),
            },
            true,
            cx,
        );
        look.set_info_facts(Some(Info {
            size: 246,
            modified: 1_700_000_000,
            kind: "MP4 video".into(),
        }));
        look.strip_shown = false;
    });
    player.update(&mut cx, |player, cx| {
        player.source_size = Some((1080, 1920));
        cx.notify();
    });
    draw(&mut cx);
    let card = cx.debug_bounds("pv1-card").expect("video card");
    assert!(
        card.size.width < px(400.),
        "portrait card needs the fallback"
    );
    let media = cx.debug_bounds("pv1-media").expect("player surface");
    let bar = cx.debug_bounds("pv1-bar").expect("video name bar");
    assert!(!look.read_with(&cx, |look, _| look.expanded));
    let strip = Bounds::new(
        point(media.left(), media.bottom() - px(STRIP)),
        size(media.size.width, px(STRIP)),
    );
    let play = caches.strip.borrow().play.expect("paused play button");
    let raster = caches.view.borrow().video_bounds.expect("video frame");
    let decoder_box = |cx: &mut VisualTestContext| {
        player.read_with(cx, |player, _| {
            let subject = player.subject.as_ref().expect("video subject");
            assert_eq!(player.state.playback, Playback::Paused);
            (subject.box_w, subject.box_h)
        })
    };
    let decoder_size = decoder_box(&mut cx);
    toggle(&look, &mut cx);
    let info = cx.debug_bounds("pv1-info").expect("video info");
    assert!(
        !info.intersects(&strip),
        "info overlaps the paused media strip: {info:?}, {strip:?}"
    );
    assert!(info.top() >= bar.bottom());
    assert_eq!(info.size.width, px(400.));
    assert!((f32::from(info.center().x - card.center().x)).abs() <= 0.5);
    assert_eq!(cx.debug_bounds("pv1-card"), Some(card));
    assert_eq!(cx.debug_bounds("pv1-media"), Some(media));
    assert_eq!(caches.strip.borrow().play, Some(play));
    assert_eq!(caches.view.borrow().video_bounds, Some(raster));
    assert_eq!(decoder_box(&mut cx), decoder_size);
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round5_info_clears_zoomed_portrait_caption(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_scale_factor_change(2.);
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.update(|_, cx| cx.set_global(crate::list::Typeface::omarchy_default().at_base(14)));
    picture(&look, &mut cx, 1080, 8000);
    look.update(&mut cx, |look, cx| look.action("zoomIn", cx));
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-bar").is_none(), "default name bar");
    assert!(cx.debug_bounds("pv1-close").is_none(), "default expansion");
    let card = cx.debug_bounds("pv1-card").expect("zoomed card");
    let raster = cx.debug_bounds("pv1-picture").expect("zoomed raster");
    let caption = cx.debug_bounds("pv1-caption").expect("zoom caption");
    toggle(&look, &mut cx);
    let info = cx.debug_bounds("pv1-info").expect("picture info");
    assert!(
        !info.intersects(&caption),
        "info overlaps the zoom caption: {info:?}, {caption:?}"
    );
    assert_eq!(info.size.width, px(280.));
    assert!((f32::from(info.center().x - card.center().x)).abs() <= 0.5);
    assert_eq!(cx.debug_bounds("pv1-card"), Some(card));
    assert_eq!(cx.debug_bounds("pv1-picture"), Some(raster));
    assert_eq!(cx.debug_bounds("pv1-caption"), Some(caption));
    cx.update(|window, _| window.remove_window());
}

#[path = "info_compat_tests.rs"]
mod compat_tests;
