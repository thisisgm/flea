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
pub(crate) struct AppIcons {
    pub(super) held: HashMap<Key, Slot>,
    pub(super) clock: u64,
    pub(super) pending: HashMap<AnyWindowHandle, HashSet<EntityId>>,
    pub(super) listening_for_close: bool,
    #[cfg(test)]
    pub(super) completion_gate: Option<async_channel::Receiver<()>>,
}

impl Global for AppIcons {}

impl AppIcons {
    #[cfg(test)]
    pub(super) fn request(&mut self, key: Key) -> Option<(u64, Option<Arc<RenderImage>>)> {
        self.request_protected(key, &HashSet::new())
    }

    /// Admits `key` without evicting any key in `protected`; returns `None` when already held or all slots are protected.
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
                .filter(|(held_key, _)| !protected.contains(*held_key))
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
