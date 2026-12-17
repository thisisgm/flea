use super::{file_icons, HashMap, Service, SharedString};
use gpui::App;

const HELD: usize = 256;
const WORKERS: usize = 4;

#[derive(Default)]
pub(super) struct Folders {
    held: HashMap<String, Entry>,
    pending: HashMap<String, (i64, u64)>,
    clock: u64,
    generation: u64,
    waiting_for_slot: bool,
}

struct Entry {
    mtime: i64,
    used: u64,
    icon: Option<SharedString>,
}

impl Folders {
    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.held.clear();
    }

    fn remember(&mut self, path: String, mtime: i64, icon: Option<SharedString>) {
        if self.held.len() >= HELD && !self.held.contains_key(&path) {
            if let Some(oldest) = self
                .held
                .iter()
                .min_by_key(|(_, item)| item.used)
                .map(|(path, _)| path.clone())
            {
                self.held.remove(&oldest);
            }
        }
        self.clock += 1;
        self.held.insert(
            path,
            Entry {
                mtime,
                used: self.clock,
                icon,
            },
        );
    }
}

pub(super) fn lookup(path: &str, mtime: i64, cx: &mut App) -> Option<SharedString> {
    if !path.starts_with('/') {
        return None;
    }
    let folders = &mut cx.default_global::<Service>().folders;
    if let Some(entry) = folders
        .held
        .get_mut(path)
        .filter(|entry| entry.mtime == mtime)
    {
        folders.clock += 1;
        entry.used = folders.clock;
        return entry.icon.clone();
    }
    if folders.pending.contains_key(path) {
        return None;
    }
    if folders.pending.len() >= WORKERS {
        folders.waiting_for_slot = true;
        return None;
    }
    let generation = folders.generation;
    folders.pending.insert(path.to_owned(), (mtime, generation));
    let path = path.to_owned();
    let worker_path = path.clone();
    let work = cx
        .background_executor()
        .spawn(async move { flea::custom_icons::folder_icon(&flea::bytename::view(&worker_path)) });
    cx.spawn(async move |cx| {
        let icon = work.await.map(SharedString::from);
        cx.update(|cx| {
            let folders = &mut cx.default_global::<Service>().folders;
            folders.pending.remove(&path);
            let current = folders.generation == generation;
            let needs_frame =
                std::mem::take(&mut folders.waiting_for_slot) || (current && icon.is_some());
            if current {
                folders.remember(path, mtime, icon);
            }
            if needs_frame {
                file_icons::notify_owners(cx);
            }
        });
    })
    .detach();
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_cache_keeps_recent_hits_and_caps_negative_results() {
        let mut cache = Folders::default();
        for index in 0..HELD {
            cache.remember(index.to_string(), 0, None);
        }
        cache.clock += 1;
        cache.held.get_mut("0").unwrap().used = cache.clock;
        cache.remember("new".into(), 0, Some("star".into()));
        assert_eq!(cache.held.len(), HELD);
        assert!(cache.held.contains_key("0"));
        assert!(!cache.held.contains_key("1"));
        cache.invalidate();
        assert!(cache.held.is_empty());
    }
}
