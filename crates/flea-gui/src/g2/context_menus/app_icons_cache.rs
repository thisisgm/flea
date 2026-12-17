use gpui::{AnyWindowHandle, EntityId, Global, RenderImage, SharedString};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(crate) const MAX_HELD_ICONS: usize = 256;
pub(super) type Key = (SharedString, u32);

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
    pub(super) visible_by_window: HashMap<AnyWindowHandle, VisibleWindow>,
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

impl AppIcons {
    #[cfg(test)]
    pub(super) fn request(&mut self, key: Key) -> Option<(u64, Option<Arc<RenderImage>>)> {
        self.request_protected(key, &HashSet::new())
    }

    pub(super) fn drop_window(&mut self, closed: gpui::WindowId) {
        self.pending
            .retain(|window, _| window.window_id() != closed);
        self.visible_by_window
            .retain(|window, _| window.window_id() != closed);
        for watching in self
            .held
            .values_mut()
            .filter_map(|slot| slot.watching.as_mut())
        {
            watching.retain(|(window, _)| window.window_id() != closed);
        }
    }

    pub(crate) fn clear_windows(&mut self, windows: &[(AnyWindowHandle, EntityId)]) {
        for (window, _) in windows {
            self.visible_by_window.remove(window);
        }
    }

    pub(super) fn begin_visible_frame(&mut self, handle: AnyWindowHandle, keys: &[Key]) -> bool {
        let entry = self.visible_by_window.entry(handle).or_default();
        let needs_reset = if !entry.active_frame {
            entry.keys.clear();
            entry.active_frame = true;
            true
        } else {
            false
        };
        entry.keys.extend(keys.iter().cloned());
        needs_reset
    }

    fn is_protected(&self, key: &Key, protected: &HashSet<Key>) -> bool {
        protected.contains(key)
            || self
                .visible_by_window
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
