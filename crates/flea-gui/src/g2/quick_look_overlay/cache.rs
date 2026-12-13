//! Decoded rasters kept only for one open Quick Look session.
use super::{photo_source::Identity, QuickLook};
use gpui::{Context, RenderImage};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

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

    pub(super) fn still_matches(&self) -> bool {
        crate::preview_quality::reuse::file_identity(&self.path) == Some(self.identity)
    }
}

fn exact(path: &Path) -> std::borrow::Cow<'_, Path> {
    path.to_str()
        .map_or(std::borrow::Cow::Borrowed(path), flea::bytename::text_path)
}

struct Entry {
    key: Key,
    image: Arc<RenderImage>,
    bytes: usize,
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

    pub(super) fn get(&mut self, key: &Key) -> Option<Arc<RenderImage>> {
        let index = self.0.iter().position(|e| e.key == *key)?;
        let entry = self.0.remove(index)?;
        let image = entry.image.clone();
        self.0.push_back(entry);
        Some(image)
    }

    pub(super) fn keys(&self) -> Vec<Key> {
        self.0.iter().map(|entry| entry.key.clone()).collect()
    }

    pub(super) fn contains(&self, image: &Arc<RenderImage>) -> bool {
        self.0.iter().any(|entry| Arc::ptr_eq(&entry.image, image))
    }
}

impl QuickLook {
    pub(super) fn keep_raster(
        &mut self,
        key: Key,
        image: Arc<RenderImage>,
        cx: &mut Context<Self>,
    ) {
        let bytes = (0..image.frame_count())
            .filter_map(|frame| image.as_bytes(frame))
            .fold(0usize, |total, pixels| total.saturating_add(pixels.len()));
        if bytes > BYTES {
            return;
        }
        let entries = &mut self.raster_cache.0;
        let old = entries
            .iter()
            .position(|entry| entry.key == key)
            .and_then(|index| entries.remove(index));
        entries.push_back(Entry { key, image, bytes });
        let mut evicted: Vec<_> = old.into_iter().collect();
        while entries.len() > IMAGES
            || entries.iter().map(|entry| entry.bytes).sum::<usize>() > BYTES
        {
            evicted.extend(entries.pop_front());
        }
        for entry in evicted {
            self.retire(Some(entry.image), cx);
        }
    }

    pub(super) fn clear_raster_cache(&mut self, cx: &mut Context<Self>) {
        for entry in std::mem::take(&mut self.raster_cache.0) {
            self.retire(Some(entry.image), cx);
        }
    }
}
