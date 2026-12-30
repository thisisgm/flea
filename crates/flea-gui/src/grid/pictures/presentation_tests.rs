use super::super::{
    demand::Demand,
    policy::{Mode, Policy},
    slot_decode_tests::Sandbox,
    surface::Want,
};
use super::*;
use crate::grid::element::{Identity, PictureKind, Thumbnail};
use crate::list::pane::Held;
use flea::protocol::RowFacts;
use gpui::{Render, RenderImage, TestAppContext, WindowHandle};
use std::sync::Arc;

const RED: [u8; 4] = [0, 0, 255, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn image(pixel: [u8; 4], edge: u32) -> Arc<RenderImage> {
    Arc::new(crate::image_frame::still(image::RgbaImage::from_pixel(
        edge,
        edge,
        image::Rgba(pixel),
    )))
}

fn request(
    pictures: &Rc<Pictures>,
    row: usize,
    identity: Identity,
    pixels: Arc<RenderImage>,
    cx: &mut Context<Host>,
) {
    let payload = Rc::new(Payload::default());
    let request = Request {
        target: None,
        payload: Rc::clone(&payload),
        _task: Task::ready(()),
    };
    let file = "/cache/identical-path.png".to_owned();
    pictures.map.borrow_mut().remember(
        row,
        Slot::Decoding {
            identity,
            image: true,
            file,
            request,
        },
    );
    pictures.present(
        row,
        &payload,
        Some(decode::Decoded {
            image: pixels,
            capped: None,
        }),
        cx,
    );
}

fn want() -> Want {
    Want {
        span: (0, 0),
        only: None,
    }
}

fn sync(
    pictures: &Rc<Pictures>,
    held: &Rc<Held>,
    window: WindowHandle<Host>,
    cx: &mut TestAppContext,
) {
    window
        .update(cx, |_, window, cx| {
            pictures.sync(
                Demand {
                    held,
                    path: "/photos",
                    live: true,
                    busy: false,
                    want: Some(want()),
                    policy: Policy {
                        mode: Mode::Images,
                        usb: false,
                        network: false,
                        phone: false,
                        languages: false,
                    },
                    target: None,
                    list: false,
                },
                window,
                cx,
                |_, _, _| {},
            );
        })
        .unwrap();
}

fn changed_mtime(cx: &mut TestAppContext, upgrade: bool) {
    let root = Sandbox::new("queued-version");
    let file = root.0.join("same-cache-path.png");
    let path = file.to_str().unwrap();
    let window = cx.add_window(|_, _| Host);
    let pictures = Rc::new(Pictures::default());
    let owner = window.update(cx, |_, _, cx| cx.entity()).unwrap();
    pictures.class("/photos", "");
    let mut held = Rc::new(Held {
        listing: 1,
        total: 1,
        start: 0,
        rows: vec![RowFacts {
            name: "edited.png".into(),
            size: 7,
            mtime: 10,
            mode: 0o100644,
            icon: "image-x-generic".into(),
            ..Default::default()
        }],
    });
    for rgba in [[255, 0, 0, 255], [0, 0, 255, 255]] {
        image::RgbaImage::from_pixel(32, 32, image::Rgba(rgba))
            .save(&file)
            .unwrap();
        sync(&pictures, &held, window, cx);
        owner.update(cx, |_, cx| {
            if upgrade {
                let mut map = pictures.map.borrow_mut();
                map.remember(
                    0,
                    Slot::Ready {
                        file: path.to_owned(),
                        image: true,
                        capped: Some(16),
                        picture: Arc::new(Thumbnail {
                            identity: Identity::of(&held.rows[0]),
                            kind: PictureKind::Image,
                            image: image([0; 4], 16),
                        }),
                        redecoding: None,
                    },
                );
                pictures.reconcile_targets(&mut map, None, cx);
            } else {
                let key = pictures.map.borrow().key.unwrap();
                assert_eq!(pictures.ask(&held, false, key, Some(want())).len(), 1);
                pictures.thumbed(held.listing, "/photos", 0, path, cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(
            pictures.presentation.borrow().pending.len(),
            (held.rows[0].mtime - 9) as usize
        );
        let mut rows = held.rows.clone();
        rows[0].mtime += 1;
        held = Rc::new(Held {
            listing: held.listing,
            total: held.total,
            start: held.start,
            rows,
        });
    }
    window
        .update(cx, |_, window, cx| {
            assert_eq!(window.run_next_frame_callbacks(cx), 1);
            let map = pictures.map.borrow();
            let Some(Slot::Ready { picture, .. }) = map.slots.get(&0) else {
                panic!("current request did not land");
            };
            assert_eq!(picture.identity.mtime, 11);
            assert_eq!(&picture.image.as_bytes(0).unwrap()[..4], &BLUE);
        })
        .unwrap();
}

#[gpui::test]
fn same_path_changed_mtime_discards_old_initial_decode(cx: &mut TestAppContext) {
    changed_mtime(cx, false);
}

#[gpui::test]
fn same_path_changed_mtime_discards_old_upgrade(cx: &mut TestAppContext) {
    changed_mtime(cx, true);
}

#[gpui::test]
fn a_grid_at_rest_lands_a_screen_of_cached_pictures_in_three_frames(cx: &mut TestAppContext) {
    const TILES: usize = 40;
    let pictures = Rc::new(Pictures::default());
    let window = cx.add_window(|_, _| Host);
    let owner = window
        .update(cx, |_, window, cx| {
            pictures.attach(window, cx);
            cx.entity()
        })
        .unwrap();
    owner.update(cx, |_, cx| {
        let identity = Identity::of(&RowFacts::default());
        for row in 0..TILES {
            request(&pictures, row, identity.clone(), image(BLUE, 16), cx);
        }
    });
    window
        .update(cx, |_, window, cx| {
            for landed in [REST_PER_FRAME, REST_PER_FRAME * 2, TILES] {
                assert_eq!(window.run_next_frame_callbacks(cx), 1);
                assert_eq!(pictures.lent(), landed);
            }
        })
        .unwrap();
}

#[gpui::test]
fn turnover_in_a_moving_grid_promotes_four_current_tiles_on_first_frame(cx: &mut TestAppContext) {
    let pictures = Rc::new(Pictures::default());
    let window = cx.add_window(|_, _| Host);
    let owner = window
        .update(cx, |_, window, cx| {
            pictures.attach(window, cx);
            cx.entity()
        })
        .unwrap();
    owner.update(cx, |_, cx| {
        let identity = Identity::of(&RowFacts::default());
        let mut released = Vec::new();
        for row in 0..PER_FRAME * 2 {
            let pixels = image(RED, 256);
            released.push(Arc::downgrade(&pixels));
            request(&pictures, row, identity.clone(), pixels, cx);
        }
        assert_eq!(
            pictures.map.borrow().retained_pixels(),
            (PER_FRAME as u64) * 2 * 256 * 256
        );
        pictures.map.borrow_mut().release();
        assert!(released
            .into_iter()
            .all(|pixels| pixels.upgrade().is_none()));
        assert_eq!(pictures.map.borrow().retained_pixels(), 0);
        for row in 0..PER_FRAME + 1 {
            request(&pictures, row, identity.clone(), image(BLUE, 16), cx);
        }
    });
    window
        .update(cx, |_, window, cx| {
            let now = cx.background_executor().now();
            assert!(pictures.map.borrow_mut().motion.deferred([0; 4], true, now));
            assert_eq!(window.run_next_frame_callbacks(cx), 1);
            assert_eq!(pictures.lent(), PER_FRAME);
            assert_eq!(window.run_next_frame_callbacks(cx), 1);
            assert_eq!(pictures.lent(), PER_FRAME + 1);
            let owner = cx.entity_id();
            for _ in 1..PER_FRAME {
                assert!(pictures.claim_refinement(window, owner));
            }
            assert!(!pictures.claim_refinement(window, owner));
            assert_eq!(window.run_next_frame_callbacks(cx), 1);
            assert_eq!(window.run_next_frame_callbacks(cx), 0);
        })
        .unwrap();
}

#[gpui::test]
fn grid_refinements_share_and_rearm_the_frame_budget(cx: &mut TestAppContext) {
    let pictures = Rc::new(Pictures::default());
    let window = cx.add_window(|_, _| Host);
    window
        .update(cx, |_, window, cx| {
            let owner = cx.entity_id();
            assert!(!pictures.claim_refinement(window, owner));
            assert_eq!(window.run_next_frame_callbacks(cx), 1);
            for _ in 0..PER_FRAME {
                assert!(pictures.claim_refinement(window, owner));
            }
            assert!(!pictures.claim_refinement(window, owner));
            assert_eq!(window.run_next_frame_callbacks(cx), 1);
            assert!(pictures.claim_refinement(window, owner));
        })
        .unwrap();
}
