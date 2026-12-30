//! Viewport-scoped emblem cache, plugin request coordinator, and display settings.
use super::{file_icons, Host};
use crate::state::Shell;
use flea::{
    gvfs_paths,
    jsondoc::Json,
    ui_logic_file_clipboard::row_path_into,
    ui_logic_plugin_settings::emblems::{
        clamp_pair, resolve, stored_max_count, valid_path, EmblemCorner, EmblemPair, MAX_PER_PATH,
    },
};
use foldhash::quality::RandomState;
use gpui::{AnyWindowHandle, App, Context, Entity, Global, Task, Window};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

#[path = "emblems/host_sync.rs"]
mod host_sync;
#[path = "emblems/responses.rs"]
mod responses;
#[cfg(test)]
pub(crate) use host_sync::dispatch_viewport;
pub(crate) use host_sync::sync_host;
pub(crate) use responses::{handle_response, receive_event};

const MAX_REMOTE_ROOTS: usize = 256;
pub(super) const MAX_VIEWPORT_PATHS: usize = 2048;

/// Live display settings for status emblem placement and count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EmblemSettings {
    pub corner: EmblemCorner,
    pub max_count: usize,
}

impl Default for EmblemSettings {
    fn default() -> Self {
        Self {
            corner: EmblemCorner::BottomRight,
            max_count: MAX_PER_PATH,
        }
    }
}

impl Global for EmblemSettings {}

pub(crate) fn apply_settings(data: &Json, cx: &mut App) {
    let next = EmblemSettings {
        corner: EmblemCorner::stored(data),
        max_count: stored_max_count(data),
    };
    let changed = cx
        .try_global::<EmblemSettings>()
        .is_none_or(|current| *current != next);
    if changed {
        cx.set_global(next);
        file_icons::notify_owners(cx);
    }
}

pub(crate) fn settings(cx: &App) -> (EmblemCorner, usize) {
    let s = cx
        .try_global::<EmblemSettings>()
        .copied()
        .unwrap_or_default();
    (s.corner, s.max_count)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rerun {
    No,
    Invalidated,
    Viewport,
}

impl Rerun {
    pub(super) fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::Viewport, _) | (_, Self::Viewport) => Self::Viewport,
            (Self::Invalidated, _) | (_, Self::Invalidated) => Self::Invalidated,
            (Self::No, Self::No) => Self::No,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DirtyReason {
    Immediate,
    Invalidated,
    BusyRetry,
    BatchContinue,
}

#[derive(Debug)]
pub(super) enum FetchState {
    Idle,
    Dirty(DirtyReason),
    InFlight {
        request_id: u64,
        paths: HashSet<String, RandomState>,
        rerun: Rerun,
    },
}

pub(super) struct PluginSlot {
    pub id: String,
    pub fingerprint: u64,
    pub cache: HashMap<String, EmblemPair, RandomState>,
    pub pending_batches: VecDeque<Vec<String>>,
    pub state: FetchState,
    pub busy_retries: u8,
    pub next_invalidation_at: Option<Instant>,
    pub retry_task: Option<Task<()>>,
}

impl PluginSlot {
    pub(super) fn new(id: String, fingerprint: u64, state: FetchState) -> Self {
        Self {
            id,
            fingerprint,
            cache: HashMap::default(),
            pending_batches: VecDeque::new(),
            state,
            busy_retries: 0,
            next_invalidation_at: None,
            retry_task: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FlushState {
    #[default]
    Idle,
    Queued,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CloseListener {
    #[default]
    Unregistered,
    Registered,
}

#[derive(Default)]
pub(super) struct WindowViewport {
    pub frame_paths: Vec<String>,
    pub frame_seen: HashSet<String, RandomState>,
    pub last_viewport: Vec<String>,
    pub flush: FlushState,
}

#[derive(Default)]
pub(crate) struct EmblemService {
    pub(super) host: Option<Entity<Host>>,
    pub(super) plugins: Vec<PluginSlot>,
    pub(super) windows: HashMap<AnyWindowHandle, WindowViewport>,
    pub(super) close_listener: CloseListener,
    pub(super) remote_roots: HashSet<String, RandomState>,
}

impl Global for EmblemService {}

/// True only while at least one healthy `emblems` plugin is enabled.
pub(crate) fn is_active(cx: &App) -> bool {
    cx.try_global::<EmblemService>()
        .is_some_and(|service| !service.plugins.is_empty())
}

/// Record the backend's storage class for a listed folder so network and phone mounts skip plugins.
pub(crate) fn record_folder_class(path: &str, class: &str, cx: &mut App) {
    if path.is_empty() {
        return;
    }
    let remote = matches!(class, "network" | "phone");
    if !remote
        && cx
            .try_global::<EmblemService>()
            .is_none_or(|s| !s.remote_roots.contains(path))
    {
        return;
    }
    let service = cx.default_global::<EmblemService>();
    if remote {
        if service.remote_roots.len() >= MAX_REMOTE_ROOTS {
            service.remote_roots.clear();
        }
        service.remote_roots.insert(path.to_owned());
    } else {
        service.remote_roots.remove(path);
    }
}

pub(super) fn path_is_remote(path: &str, remote_roots: &HashSet<String, RandomState>) -> bool {
    if !gvfs_paths::plainly_local(path) && gvfs_paths::split(path).is_some() {
        return true;
    }
    remote_roots.iter().any(|root| {
        path == root
            || path
                .strip_prefix(root.as_str())
                .is_some_and(|rest| rest.starts_with('/') || root == "/")
    })
}

pub(super) fn is_remote_path(path: &str, cx: &App) -> bool {
    if !gvfs_paths::plainly_local(path) && gvfs_paths::split(path).is_some() {
        return true;
    }
    cx.try_global::<EmblemService>()
        .is_some_and(|service| path_is_remote(path, &service.remote_roots))
}

pub(super) fn ensure_close_listener(cx: &mut App) {
    let register = {
        let service = cx.default_global::<EmblemService>();
        if service.close_listener == CloseListener::Unregistered {
            service.close_listener = CloseListener::Registered;
            true
        } else {
            false
        }
    };
    if register {
        cx.on_window_closed(|cx, closed| host_sync::window_closed(closed, cx))
            .detach();
    }
}

/// Clear the per-window viewport scratch buffer at the start of a frame. Zero cost when inactive.
pub(crate) fn begin_frame(window: &Window, cx: &mut App) {
    if !is_active(cx) {
        return;
    }
    ensure_close_listener(cx);
    let handle = window.window_handle();
    let should_schedule = {
        let service = cx.default_global::<EmblemService>();
        let entry = service.windows.entry(handle).or_default();
        entry.frame_paths.clear();
        entry.frame_seen.clear();
        if !entry.last_viewport.is_empty() && entry.flush == FlushState::Idle {
            entry.flush = FlushState::Queued;
            true
        } else {
            false
        }
    };
    if should_schedule {
        cx.defer(move |cx| host_sync::flush_window(handle, cx));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Active {
    Off,
    On,
}

/// Per-view frame helper for resolving row emblems and gathering visible viewport paths.
pub(crate) struct Frame<'a> {
    base: Option<&'a str>,
    path: String,
    paths: Vec<String>,
    active: Active,
    max_count: usize,
}

impl<'a> Frame<'a> {
    pub(crate) fn new(base: Option<&'a str>, cx: &App) -> Self {
        let (_, max_count) = settings(cx);
        let active = if base.is_some_and(|b| !is_remote_path(b, cx)) && is_active(cx) {
            Active::On
        } else {
            Active::Off
        };
        Self {
            base,
            path: String::new(),
            paths: Vec::new(),
            active,
            max_count,
        }
    }

    pub(crate) fn row(&mut self, name: &str, xattr: EmblemPair, cx: &App) -> EmblemPair {
        if self.active == Active::Off {
            return clamp_pair(xattr, self.max_count);
        }
        let Some(base) = self.base else {
            return clamp_pair(xattr, self.max_count);
        };
        if name.starts_with('/') {
            self.path.clear();
            self.path.push_str(name);
        } else {
            row_path_into(&mut self.path, base, name);
        }
        if !valid_path(&self.path) || is_remote_path(&self.path, cx) {
            return clamp_pair(xattr, self.max_count);
        }
        if self.paths.len() < MAX_VIEWPORT_PATHS {
            self.paths.push(self.path.clone());
        }
        resolve_cached(&self.path, xattr, self.max_count, cx)
    }

    pub(crate) fn finish(self, window: &Window, cx: &mut App) {
        if !is_active(cx) {
            return;
        }
        ensure_close_listener(cx);
        let handle = window.window_handle();
        let should_schedule = {
            let service = cx.default_global::<EmblemService>();
            let view = service.windows.entry(handle).or_default();
            if self.active == Active::On {
                for path in self.paths {
                    if view.frame_paths.len() >= MAX_VIEWPORT_PATHS {
                        break;
                    }
                    if view.frame_seen.insert(path.clone()) {
                        view.frame_paths.push(path);
                    }
                }
            }
            if view.flush == FlushState::Idle {
                view.flush = FlushState::Queued;
                true
            } else {
                false
            }
        };
        if should_schedule {
            cx.defer(move |cx| host_sync::flush_window(handle, cx));
        }
    }
}

fn resolve_cached(path: &str, xattr: EmblemPair, max_count: usize, cx: &App) -> EmblemPair {
    let Some(service) = cx.try_global::<EmblemService>() else {
        return clamp_pair(xattr, max_count);
    };
    resolve(
        path,
        service.plugins.iter().map(|slot| &slot.cache),
        xattr,
        max_count,
    )
}

#[cfg(test)]
pub(crate) fn install_for_test(entries: Vec<(String, HashMap<String, EmblemPair>)>, cx: &mut App) {
    let service = cx.default_global::<EmblemService>();
    service.plugins = entries
        .into_iter()
        .map(|(id, cache)| {
            let mut slot = PluginSlot::new(id, 1, FetchState::Idle);
            slot.cache = cache.into_iter().collect();
            slot
        })
        .collect();
}

impl Shell {
    pub(crate) fn plugin_emblems_sync(&mut self, window: &Window, cx: &mut Context<Self>) {
        file_icons::register_owner(window, cx.entity_id(), cx);
        if let Some(host) = &self.plugins.host {
            sync_host(host, cx);
        }
    }
}

#[cfg(test)]
#[path = "emblems_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "emblems_regression_tests.rs"]
mod regression_tests;

#[cfg(test)]
#[path = "emblems_batching_tests.rs"]
mod batching_tests;

#[cfg(test)]
#[path = "emblems_lifecycle_tests.rs"]
mod lifecycle_tests;
