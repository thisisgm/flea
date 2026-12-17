use super::{file_icons, Service, SharedString};
use gpui::{AnyWindowHandle, App};
use std::{collections::HashMap, path::Path};

const HELD: usize = 256;
const WORKERS: usize = 4;

type Paths = HashMap<String, i64>;

#[derive(Default)]
pub(super) struct Folders {
    held: HashMap<String, Entry>,
    deferred: HashMap<String, i64>,
    pending: HashMap<String, Pending>,
    visible: HashMap<AnyWindowHandle, Demand>,
    listening: bool,
    #[cfg(test)]
    pub(super) started: Vec<String>,
    #[cfg(test)]
    pub(super) completion_gate: Option<async_channel::Receiver<()>>,
}

#[derive(Default)]
struct Demand {
    open_frame: bool,
    paths: Paths,
}

struct Entry {
    mtime: i64,
    icon: Option<SharedString>,
}

struct Pending {
    mtime: i64,
    stale: bool,
}

impl Folders {
    pub(super) fn invalidate(&mut self) {
        self.held.clear();
        self.deferred.clear();
        for job in self.pending.values_mut() {
            job.stale = true;
        }
    }

    fn refresh(&mut self, base: &str) {
        let parent = Path::new(base);
        let in_folder = |path: &str| {
            let path = Path::new(path);
            path == parent || path.parent() == Some(parent)
        };
        self.held.retain(|path, _| !in_folder(path));
        self.deferred.retain(|path, _| !in_folder(path));
        for (path, job) in &mut self.pending {
            job.stale |= in_folder(path);
        }
    }

    fn begin(&mut self, owner: AnyWindowHandle, paths: Vec<(String, i64)>) -> bool {
        if paths.is_empty() && !self.visible.contains_key(&owner) {
            return false;
        }
        let demand = self.visible.entry(owner).or_default();
        let first = !demand.open_frame;
        if first {
            demand.paths.clear();
            demand.open_frame = true;
        }
        demand.paths.extend(paths);
        first
    }

    fn finish(&mut self, owner: AnyWindowHandle) {
        if let Some(demand) = self.visible.get_mut(&owner) {
            demand.open_frame = false;
        }
        self.visible.retain(|_, demand| !demand.paths.is_empty());
    }

    fn schedule(&mut self) -> Vec<String> {
        let wanted = self
            .visible
            .values()
            .flat_map(|demand| demand.paths.iter())
            .collect::<HashMap<_, _>>();
        self.held.retain(|path, _| wanted.contains_key(path));
        self.deferred.retain(|path, _| wanted.contains_key(path));
        let mut reserved = self.held.len()
            + self
                .pending
                .keys()
                .filter(|path| wanted.contains_key(path) && !self.held.contains_key(*path))
                .count();
        let mut jobs = Vec::new();
        for (path, &mtime) in wanted {
            if self.pending.len() == WORKERS {
                break;
            }
            if self.pending.contains_key(path) || self.deferred.get(path) == Some(&mtime) {
                continue;
            }
            if let Some(entry) = self.held.get(path) {
                if entry.mtime == mtime {
                    continue;
                }
            } else {
                if reserved >= HELD {
                    continue;
                }
                reserved += 1;
            }
            self.pending.insert(
                path.clone(),
                Pending {
                    mtime,
                    stale: false,
                },
            );
            jobs.push(path.clone());
        }
        jobs
    }

    fn complete(&mut self, path: String, result: Option<Option<SharedString>>) -> bool {
        let Some(job) = self.pending.remove(&path) else {
            return false;
        };
        if job.stale {
            return true;
        }
        if !self
            .visible
            .values()
            .any(|demand| demand.paths.get(&path) == Some(&job.mtime))
        {
            return false;
        }
        let Some(icon) = result else {
            self.deferred.insert(path, job.mtime);
            return false;
        };
        // A completed probe frees capacity, so transiently deferred paths can retry without spinning.
        self.deferred.clear();
        // A previously offscreen job can become visible after other jobs took its space.
        if self.held.len() >= HELD && !self.held.contains_key(&path) {
            return false;
        }
        let previous = self.held.insert(
            path,
            Entry {
                mtime: job.mtime,
                icon: icon.clone(),
            },
        );
        previous.and_then(|entry| entry.icon) != icon
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.held.is_empty()
            && self.deferred.is_empty()
            && self.pending.is_empty()
            && self.visible.is_empty()
    }
}

pub(super) fn lookup(path: &str, cx: &App) -> Option<SharedString> {
    cx.try_global::<Service>()?
        .folders
        .held
        .get(path)?
        .icon
        .clone()
}

pub(super) fn refresh(base: &str, cx: &mut App) {
    if let Some(service) = cx.try_global::<Service>().filter(|service| service.enabled) {
        if !service.folders.visible.is_empty() {
            cx.global_mut::<Service>().folders.refresh(base);
            dispatch(cx);
            file_icons::notify_owners(cx);
        }
    }
}

pub(super) fn frame(paths: Vec<(String, i64)>, owner: AnyWindowHandle, cx: &mut App) {
    let Some(service) = cx.try_global::<Service>() else {
        return;
    };
    if paths.is_empty() && !service.folders.visible.contains_key(&owner) {
        return;
    }
    let folders = &mut cx.global_mut::<Service>().folders;
    if !folders.listening {
        folders.listening = true;
        cx.on_window_closed(|cx, closed| {
            cx.global_mut::<Service>()
                .folders
                .visible
                .retain(|win, _| win.window_id() != closed);
            dispatch(cx);
        })
        .detach();
    }
    if cx.global_mut::<Service>().folders.begin(owner, paths) {
        cx.defer(move |cx| {
            cx.global_mut::<Service>().folders.finish(owner);
            dispatch(cx);
        });
    }
}

fn dispatch(cx: &mut App) {
    for path in cx.global_mut::<Service>().folders.schedule() {
        #[cfg(test)]
        let completion_gate = {
            let folders = &mut cx.global_mut::<Service>().folders;
            folders.started.push(path.clone());
            folders.completion_gate.clone()
        };
        let worker_path = path.clone();
        let work = cx.background_executor().spawn(async move {
            flea::custom_icons::probe_folder_icon(&flea::bytename::view(&worker_path))
        });
        cx.spawn(async move |cx| {
            let result = work.await.map(|icon| icon.map(SharedString::from));
            #[cfg(test)]
            if let Some(gate) = completion_gate {
                let _ = gate.recv().await;
            }
            cx.update(|cx| {
                if cx.global_mut::<Service>().folders.complete(path, result) {
                    file_icons::notify_owners(cx);
                }
                dispatch(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
