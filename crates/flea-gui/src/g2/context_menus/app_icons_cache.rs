use gpui::{AnyWindowHandle, EntityId, Global, RenderImage, SharedString};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(crate) const MAX_HELD_ICONS: usize = 256;
pub(super) type Key = (SharedString, u32);

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum Demand {
    Listing,
    Overlay,
}

type Batch = (AnyWindowHandle, Demand);

pub(super) struct Slot {
    pub(super) request: u64,
    pub(super) used: u64,
    pub(super) image: Option<Arc<RenderImage>>,
    pub(super) watching: Option<HashSet<(AnyWindowHandle, EntityId)>>,
}

#[derive(Default)]
pub(super) struct VisibleWindow {
    pub(super) active_frame: bool,
    pub(super) keys: HashSet<Key>,
}

#[derive(Default)]
pub(crate) struct AppIcons {
    pub(super) held: HashMap<Key, Slot>,
    pub(super) clock: u64,
    pub(super) pending: HashMap<AnyWindowHandle, HashSet<EntityId>>,
    visible: HashMap<Batch, VisibleWindow>,
    pub(super) listening_for_close: bool,
    #[cfg(test)]
    pub(super) completion_gate: Option<async_channel::Receiver<()>>,
    #[cfg(test)]
    pub(super) raster_starts: usize,
}

impl Global for AppIcons {}

pub(crate) fn invalidate(icon: &str, cx: &mut gpui::App) {
    let Some(cache) = cx.try_global::<AppIcons>() else {
        return;
    };
    let keys: Vec<_> = cache
        .held
        .keys()
        .filter(|(name, _)| name.as_ref() == icon)
        .cloned()
        .collect();
    for key in keys {
        if let Some(image) = cx
            .global_mut::<AppIcons>()
            .held
            .remove(&key)
            .and_then(|slot| slot.image)
            .filter(|image| Arc::strong_count(image) == 1)
        {
            cx.drop_image(image, None);
        }
    }
}

pub(super) fn submit(batch: Batch, keys: &[Key], cx: &mut gpui::App) {
    if keys.is_empty()
        && cx
            .try_global::<AppIcons>()
            .is_none_or(|cache| !cache.visible.contains_key(&batch))
    {
        return;
    }
    if cx
        .default_global::<AppIcons>()
        .begin_visible_frame(batch, keys)
    {
        cx.defer(move |cx| {
            let visible = &mut cx.global_mut::<AppIcons>().visible;
            if let Some(entry) = visible.get_mut(&batch) {
                if entry.keys.is_empty() {
                    visible.remove(&batch);
                } else {
                    entry.active_frame = false;
                }
            }
        });
    }
}

impl AppIcons {
    #[cfg(test)]
    pub(super) fn request(&mut self, key: Key) -> Option<(u64, Option<Arc<RenderImage>>)> {
        self.request_protected(key, &HashSet::new())
    }

    pub(super) fn drop_window(&mut self, closed: gpui::WindowId) {
        self.pending
            .retain(|window, _| window.window_id() != closed);
        self.visible
            .retain(|(window, _), _| window.window_id() != closed);
        for watching in self
            .held
            .values_mut()
            .filter_map(|slot| slot.watching.as_mut())
        {
            watching.retain(|(window, _)| window.window_id() != closed);
        }
    }

    fn begin_visible_frame(&mut self, batch: Batch, keys: &[Key]) -> bool {
        if keys.is_empty() && !self.visible.contains_key(&batch) {
            return false;
        }
        let entry = self.visible.entry(batch).or_default();
        let first = !entry.active_frame;
        if first {
            entry.keys.clear();
            entry.active_frame = true;
        }
        entry.keys.extend(keys.iter().cloned());
        first
    }

    pub(super) fn is_protected(&self, key: &Key, protected: &HashSet<Key>) -> bool {
        protected.contains(key)
            || self
                .visible
                .values()
                .any(|window| window.keys.contains(key))
    }

    /// Admits `key` without evicting any key in `protected` or any open window's visible batch.
    pub(super) fn request_protected(
        &mut self,
        key: Key,
        protected: &HashSet<Key>,
    ) -> Option<(u64, Option<Arc<RenderImage>>)> {
        self.clock += 1;
        if let Some(slot) = self.held.get_mut(&key) {
            slot.used = self.clock;
            return None;
        }
        let evicted = if self.held.len() == MAX_HELD_ICONS {
            let oldest = self
                .held
                .iter()
                .filter(|(held_key, _)| !self.is_protected(held_key, protected))
                .min_by_key(|(_, slot)| slot.used)?
                .0
                .clone();
            self.held.remove(&oldest).and_then(|slot| slot.image)
        } else {
            None
        };
        self.held.insert(
            key,
            Slot {
                request: self.clock,
                used: self.clock,
                image: None,
                watching: Some(HashSet::new()),
            },
        );
        #[cfg(test)]
        {
            self.raster_starts += 1;
        }
        Some((self.clock, evicted))
    }

    pub(super) fn complete(&mut self, key: &Key, request: u64, image: Arc<RenderImage>) -> bool {
        let Some(slot) = self
            .held
            .get_mut(key)
            .filter(|slot| slot.request == request)
        else {
            return false;
        };
        slot.image = Some(image);
        true
    }
}
