use super::{
    doc::{Doc, Media, View},
    *,
};
use crate::g2::{
    media_preview::{
        player::{MediaPlayer, Subject as MediaSubject},
        sandbox::Sandbox,
        sound::MediaSound,
    },
    model_preview::{
        seam::{NoReader, Wire},
        view::{Model3dView, Phase},
    },
};
use gpui::{AppContext, TestAppContext};
use std::rc::Rc;

fn image() -> Arc<RenderImage> {
    Arc::new(RenderImage::from_bgra(2, 2, vec![255; 16]).unwrap())
}

#[gpui::test]
fn video_uses_a_poster_or_a_real_frame_before_reveal(cx: &mut TestAppContext) {
    cx.update(|cx| {
        MediaSound::install(50, None, cx);
        let player = cx.new(|cx| {
            let backend = Rc::new(Sandbox::current().unwrap());
            let mut player = MediaPlayer::new(backend, None, cx);
            player.subject = Some(MediaSubject {
                path: "/sample.mp4".into(),
                video: true,
                box_w: 480,
                box_h: 320,
                autoplay: true,
            });
            player.state.media = flea::ui_logic_media_preview::player::Media::Loading;
            player
        });
        let mut media = Media {
            player: player.clone(),
            known: Default::default(),
            caches: Default::default(),
            typeface: crate::list::Typeface::omarchy_default(),
            video: true,
            poster: None,
        };
        assert!(!media.ready(cx));
        media.poster = Some(image());
        assert!(media.ready(cx));
        media.poster = None;
        player.update(cx, |player, _| player.frame = Some(image()));
        assert!(media.ready(cx));
    });
}

#[gpui::test]
fn audio_only_loaded_video_becomes_ready_without_a_frame(cx: &mut TestAppContext) {
    use flea::ui_logic_media_preview::frame::Event;

    cx.update(|cx| {
        MediaSound::install(50, None, cx);
        let player = cx.new(|cx| {
            let backend = Rc::new(Sandbox::current().unwrap());
            let mut player = MediaPlayer::new(backend, None, cx);
            player.subject = Some(MediaSubject {
                path: "/audio-only.mp4".into(),
                video: true,
                box_w: 480,
                box_h: 320,
                autoplay: true,
            });
            player.state.media = flea::ui_logic_media_preview::player::Media::Loading;
            player.state.has_video = true;
            player
        });
        let media = Media {
            player: player.clone(),
            known: Default::default(),
            caches: Default::default(),
            typeface: crate::list::Typeface::omarchy_default(),
            video: true,
            poster: None,
        };
        assert!(!media.ready(cx));
        player.update(cx, |player, cx| {
            player.test_event(
                Event::Loaded {
                    video: false,
                    duration_ms: 5_000,
                },
                cx,
            );
        });
        assert!(media.ready(cx));
    });
}

struct SilentWire;
impl Wire for SilentWire {
    fn send(&self, _: String) -> bool {
        true
    }
}

#[gpui::test]
fn model_geometry_without_its_first_raster_cannot_reveal(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let model = cx.new(|cx| {
            let mut view = Model3dView::new(
                flea::ui_logic_model_preview::control::Surface::QuickLook,
                Rc::new(SilentWire),
                Arc::new(NoReader),
                Arc::new(crate::test_catalogs::english()),
                cx,
            );
            view.phase = Phase::Ready;
            view
        });
        let doc = Doc {
            view: View::Model(model.clone()),
            path: "/shape.obj".into(),
            page: 0,
        };
        assert!(!doc.ready(cx));
        model.update(cx, |model, _| model.presented.borrow_mut().present(image()));
        assert!(doc.ready(cx));
    });
}

#[gpui::test]
fn an_unknown_pending_subject_draws_only_its_waiting_card_at_the_deadline(cx: &mut TestAppContext) {
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    look.update(cx, |look, cx| {
        look.open(
            Subject {
                name: "unknown".into(),
                hidden: false,
                icon: String::new(),
                mode: 0o100644,
                state: State::Unsupported,
                shape: Shape::unknown(State::Unsupported),
                body: Body::Pending,
            },
            false,
            cx,
        );
    });
    let draw = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    };
    draw(cx);
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(cx);
    assert!(cx.debug_bounds("pv1-card").is_none());
    assert!(cx.debug_bounds("pv1-waiting").is_none());
    cx.executor().advance_clock(Duration::from_millis(
        crate::feedback::delay::SHOW_AFTER_MS - 200,
    ));
    draw(cx);
    assert!(cx.debug_bounds("pv1-card").is_none());
    assert!(cx.debug_bounds("pv1-waiting").is_some());
    look.read_with(cx, |look, _| {
        assert_eq!(look.observations.borrow().empty_frames, 0)
    });
}

#[cfg(test)]
impl QuickLook {
    pub(crate) fn seed_picture_cache(
        &mut self,
        path: &Path,
        image: Arc<RenderImage>,
        cx: &mut Context<Self>,
    ) {
        let size = image.size(0);
        let (w, h) = (size.width.0 as u32, size.height.0 as u32);
        let key = cache::Key::read(path, (w, h)).unwrap();
        let profile = super::backdrop::analyze(&image);
        let shape = super::Shape {
            kind: super::State::Image,
            known: true,
            w: f64::from(w),
            h: f64::from(h),
            orient: 1,
        };
        self.keep_raster(key, image, profile, Some(shape), cx);
    }
}

#[gpui::test]
fn quick_look_profiles_a_transparent_interim_before_swapping_the_held_card(
    cx: &mut TestAppContext,
) {
    let look = cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let subject = |name: &str, body| Subject {
        name: name.into(),
        hidden: false,
        icon: "image-png".into(),
        mode: 0o100644,
        state: State::Image,
        shape: Shape::unknown(State::Image),
        body,
    };
    look.update(cx, |look, cx| {
        look.open(
            subject(
                "previous",
                Body::Text {
                    lines: vec!["previous file".into()],
                    count: "1".into(),
                },
            ),
            true,
            cx,
        );
        let path = std::path::PathBuf::from("/transparent.png");
        look.open(
            subject(
                "transparent.png",
                Body::Image {
                    path: path.clone(),
                    w: 2.,
                    h: 2.,
                },
            ),
            false,
            cx,
        );
        assert!(look.held.is_some());
        let pixels = [255, 255, 255, 255, 0, 0, 0, 0].repeat(2);
        let interim = Arc::new(RenderImage::from_bgra(2, 2, pixels).unwrap());
        let expected = backdrop::analyze(&interim);
        look.picture_interim(path, interim, 1., cx);
        assert!(look.is_revealed());
        assert!(look.held.is_none());
        assert_eq!(look.svg.as_ref().unwrap().profile, Some(expected));
    });
}
