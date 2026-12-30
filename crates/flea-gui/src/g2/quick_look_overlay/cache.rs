//! Bounded decoded rasters shared by Quick Look opens and adjacent prefetch.
use super::{backdrop::ContentProfile, photo_source::Identity, QuickLook};
use gpui::{Context, RenderImage};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "cache_reopen.rs"]
mod reopen;

const IMAGES: usize = 5;
const BYTES: usize = 64 << 20;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    path: PathBuf,
    identity: Identity,
    target: (u32, u32),
}

impl Key {
    pub(super) fn read(path: &Path, target: (u32, u32)) -> Option<Self> {
        let path = exact(path);
        let identity = crate::preview_quality::reuse::file_identity(&path)?;
        Some(Self {
            path: path.into_owned(),
            identity,
            target,
        })
    }

    pub(super) fn new(path: &Path, target: (u32, u32), identity: Identity) -> Self {
        Self {
            path: exact(path).into_owned(),
            identity,
            target,
        }
    }

    pub(super) fn identity(&self) -> Identity {
        self.identity
    }

    pub(super) fn still_matches(&self) -> bool {
        crate::preview_quality::reuse::file_identity(&self.path) == Some(self.identity)
    }
}

fn exact(path: &Path) -> std::borrow::Cow<'_, Path> {
    path.to_str()
        .map_or(std::borrow::Cow::Borrowed(path), flea::bytename::text_path)
}

#[derive(Clone)]
struct Entry {
    shape: Option<super::Shape>,
    key: Key,
    image: Arc<RenderImage>,
    bytes: usize,
    profile: ContentProfile,
}

#[derive(Default)]
pub(super) struct Cache(VecDeque<Entry>);

impl Cache {
    pub(super) fn has_target(&self, path: &Path, target: (u32, u32)) -> bool {
        let path = exact(path);
        self.0
            .iter()
            .any(|e| e.key.path == *path && e.key.target == target)
    }

    pub(super) fn get(&mut self, key: &Key) -> Option<(Arc<RenderImage>, ContentProfile)> {
        let index = self.0.iter().position(|e| e.key == *key)?;
        let entry = self.0.remove(index)?;
        let result = (entry.image.clone(), entry.profile);
        self.0.push_back(entry);
        Some(result)
    }

    fn by_path(&self, path: &Path) -> Option<(Key, super::Shape)> {
        let path = exact(path);
        self.0.iter().rev().find_map(|entry| {
            if entry.key.path == *path {
                Some((entry.key.clone(), entry.shape?))
            } else {
                None
            }
        })
    }

    pub(super) fn keys(&self) -> Vec<Key> {
        self.0.iter().map(|entry| entry.key.clone()).collect()
    }

    pub(super) fn contains(&self, image: &Arc<RenderImage>) -> bool {
        self.0.iter().any(|entry| Arc::ptr_eq(&entry.image, image))
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl QuickLook {
    pub(super) fn release_closed_cache(&mut self, cx: &mut Context<Self>) {
        // Drop cached scalable vectors on close so reopened SVGs rasterize fresh, and release
        // every cached GPU atlas tile while keeping warm raster photos ready for 0ms reopen.
        let mut retained = VecDeque::with_capacity(self.raster_cache.0.len());
        let mut tiles = Vec::with_capacity(self.raster_cache.0.len());
        for entry in std::mem::take(&mut self.raster_cache.0) {
            let vector = entry
                .key
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(flea::ui_logic_preview_core::pixels::is_scalable_vector_name);
            tiles.push(entry.image.clone());
            if !vector {
                retained.push_back(entry);
            }
        }
        self.raster_cache.0 = retained;
        for image in tiles {
            if !self
                .svg
                .as_ref()
                .and_then(|svg| svg.image.as_ref())
                .is_some_and(|svg| Arc::ptr_eq(svg, &image))
                && !self
                    .held_raster()
                    .is_some_and(|held| Arc::ptr_eq(held, &image))
                && !self
                    .retired
                    .iter()
                    .any(|retired| Arc::ptr_eq(retired, &image))
            {
                self.retired.push(image);
            }
        }
        self.schedule_retire(cx);
    }

    pub(crate) fn cached_picture(&self, path: &Path) -> bool {
        let path = exact(path);
        self.raster_cache
            .0
            .iter()
            .any(|entry| entry.key.path == *path && entry.shape.is_some())
    }

    pub(super) fn keep_raster(
        &mut self,
        key: Key,
        image: Arc<RenderImage>,
        profile: ContentProfile,
        shape: Option<super::Shape>,
        cx: &mut Context<Self>,
    ) {
        if self
            .raster_cache
            .0
            .iter()
            .any(|entry| entry.key == key && Arc::ptr_eq(&entry.image, &image))
        {
            return;
        }
        let bytes = (0..image.frame_count())
            .filter_map(|frame| image.as_bytes(frame))
            .fold(0usize, |total, pixels| total.saturating_add(pixels.len()));
        // Vector fits change on every resize. Only the latest size should pin an atlas tile.
        let vector = key
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(flea::ui_logic_preview_core::pixels::is_scalable_vector_name);
        if bytes > BYTES && !vector {
            return;
        }
        let entries = &mut self.raster_cache.0;
        let old = entries
            .iter()
            .position(|entry| entry.key == key || (vector && entry.key.path == key.path))
            .and_then(|index| entries.remove(index));
        if bytes <= BYTES {
            entries.push_back(Entry {
                shape,
                key,
                image,
                bytes,
                profile,
            });
        }
        let mut evicted: Vec<_> = old.into_iter().collect();
        while entries.len() > IMAGES
            || entries.iter().map(|entry| entry.bytes).sum::<usize>() > BYTES
        {
            evicted.extend(entries.pop_front());
        }
        for entry in evicted {
            self.retire(Some(entry.image), cx);
        }
        super::jail::release_rests();
    }
}

#[cfg(test)]
mod limit_tests {
    use super::*;
    use crate::g2::quick_look_overlay::{Body, Subject};
    use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
    use gpui::{AppContext, TestAppContext};

    const RGBA_BYTES: usize = 4;

    fn keep(look: &mut QuickLook, key: Key, image: Arc<RenderImage>, cx: &mut Context<QuickLook>) {
        let profile = super::super::backdrop::analyze(&image);
        look.keep_raster(key, image, profile, None, cx);
    }

    fn key(index: usize) -> Key {
        Key::new(
            Path::new(&format!("/cache/{index}.png")),
            (16, 16),
            (0, 0, 0, 0, 0, 0, 0),
        )
    }

    fn raster(width: u32, height: u32) -> Arc<RenderImage> {
        Arc::new(crate::image_frame::still(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([255; RGBA_BYTES]),
        )))
    }

    fn cache_order(look: &QuickLook, indices: impl IntoIterator<Item = usize>) {
        assert!(look
            .raster_cache
            .keys()
            .into_iter()
            .eq(indices.into_iter().map(key)));
    }

    #[gpui::test]
    fn resizing_a_vector_retires_only_its_previous_fit(cx: &mut TestAppContext) {
        let (look, mut cx) =
            cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
        look.update(&mut cx, |look, cx| {
            let mut fit = key(0);
            fit.path.set_extension("svg");
            let mut larger = fit.clone();
            larger.target = (32, 32);
            keep(look, key(1), raster(16, 16), cx);
            keep(look, fit.clone(), raster(16, 16), cx);
            keep(look, larger.clone(), raster(32, 32), cx);
            assert!(look.raster_cache.get(&fit).is_none());
            assert!(look.raster_cache.get(&larger).is_some());
            assert!(look.raster_cache.get(&key(1)).is_some());
        });
    }

    #[gpui::test]
    fn cache_evicts_the_oldest_image_over_the_count_limit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let look = cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english())));
            look.update(cx, |look, cx| {
                for index in 0..=IMAGES {
                    keep(look, key(index), raster(16, 16), cx);
                }
                assert_eq!(look.raster_cache.0.len(), IMAGES);
                cache_order(look, 1..=IMAGES);
                assert!(look.raster_cache.get(&key(0)).is_none());
            });
        });
    }

    #[gpui::test]
    fn cache_evicts_multiple_oldest_images_to_fit_the_byte_limit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let look = cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english())));
            look.update(cx, |look, cx| {
                let width = 1024;
                let row_bytes = width as usize * RGBA_BYTES;
                // Each small raster exceeds a quarter of the budget by at most one row.
                let height = (BYTES / 4 / row_bytes + 1) as u32;
                for index in 0..3 {
                    keep(look, key(index), raster(width, height), cx);
                }
                cache_order(look, 0..3);
                keep(look, key(3), raster(2 * width, height), cx);
                cache_order(look, [2, 3]);
                let bytes = look
                    .raster_cache
                    .0
                    .iter()
                    .map(|entry| entry.bytes)
                    .sum::<usize>();
                assert_eq!(bytes, 3 * row_bytes * height as usize);
                assert!(bytes <= BYTES);
            });
        });
    }

    #[gpui::test]
    fn cache_reuse_moves_the_image_to_the_back_of_the_lru(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let look = cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english())));
            look.update(cx, |look, cx| {
                for index in 0..IMAGES {
                    keep(look, key(index), raster(16, 16), cx);
                }
                let (reused, profile) = look.raster_cache.get(&key(0)).expect("cached image");
                assert_eq!(profile, super::super::backdrop::analyze(&reused));
                keep(look, key(IMAGES), raster(16, 16), cx);
                cache_order(look, (2..IMAGES).chain([0, IMAGES]));
                assert!(look.raster_cache.contains(&reused));
                assert!(look.raster_cache.get(&key(1)).is_none());
            });
        });
    }

    #[gpui::test]
    fn cache_retires_unheld_evictions_but_keeps_the_held_atlas_tile(cx: &mut TestAppContext) {
        let (look, mut cx) =
            cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
        let active = raster(16, 16);
        look.update(&mut cx, |look, cx| {
            let path = key(0).path;
            look.manual_raster = true;
            look.open(
                Subject {
                    name: "0.png".into(),
                    hidden: false,
                    icon: "image-png".into(),
                    mode: 0o100644,
                    state: State::Image,
                    shape: Shape {
                        kind: State::Image,
                        known: true,
                        w: 16.,
                        h: 16.,
                        orient: 1,
                    },
                    body: Body::Image {
                        path: path.clone(),
                        w: 16.,
                        h: 16.,
                    },
                },
                true,
                cx,
            );
            look.picture_interim(path, active.clone(), 1., cx);
            keep(look, key(0), active.clone(), cx);
        });
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
            assert!(window.has_image_atlas_entry(&active));
        });
        let unheld = raster(16, 16);
        let unheld_id = unheld.id;
        let unheld_weak = Arc::downgrade(&unheld);
        look.update(&mut cx, |look, cx| {
            look.hold_card(cx);
            assert!(look
                .held_raster()
                .is_some_and(|image| Arc::ptr_eq(image, &active)));
            keep(look, key(1), unheld, cx);
            for index in 2..IMAGES + 2 {
                keep(look, key(index), raster(16, 16), cx);
            }
            cache_order(look, 2..IMAGES + 2);
        });
        cx.run_until_parked();
        look.read_with(&cx, |look, _| {
            assert_eq!(look.retired_ids, [unheld_id]);
            assert!(Arc::strong_count(&active) > 1);
        });
        assert!(unheld_weak.upgrade().is_none());
        assert!(cx.update(|window, _| window.has_image_atlas_entry(&active)));

        let active_id = active.id;
        drop(active);
        look.update(&mut cx, |look, cx| look.release_held(cx));
        cx.run_until_parked();
        look.read_with(&cx, |look, _| {
            assert_eq!(look.retired_ids, [unheld_id, active_id])
        });
        cx.update(|window, _| window.remove_window());
    }
}
