//! Cached MIME-to-icon mappings from `file-icons` plugins, resolved only for visible rows.
use super::host::FileIconsReply;
use super::menu::mime::Db;
use crate::{g2::context_menus::app_icons, state::Shell};
use flea::{
    jsondoc::Json,
    mime_aliases::Aliases,
    ui_logic_plugin_settings::{
        file_icons::{FileIcons, ResolvedFileIcons},
        schema::Value,
    },
};
use gpui::{
    fill, AnyWindowHandle, App, Bounds, Context, EntityId, Global, Hsla, Pixels, SharedString,
    Window,
};
use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

#[derive(Default)]
pub(crate) struct FileIconService {
    map: Arc<FileIcons>,
    resolved: Arc<ResolvedFileIcons>,
    mimes: Option<Arc<(Db, Aliases)>>,
    loading_mimes: bool,
    settled: HashMap<String, u64>,
    in_flight: HashMap<String, (u64, u64)>,
    owners: HashSet<(AnyWindowHandle, EntityId)>,
    listening_for_close: bool,
}

impl Global for FileIconService {}

fn plugin_fingerprint(version: &str, settings: &[(String, Value)]) -> u64 {
    let mut hasher = DefaultHasher::new();
    version.hash(&mut hasher);
    for (key, value) in settings {
        key.hash(&mut hasher);
        match value {
            Value::Bool(v) => {
                1u8.hash(&mut hasher);
                v.hash(&mut hasher);
            }
            Value::Int(v) => {
                2u8.hash(&mut hasher);
                v.hash(&mut hasher);
            }
            Value::Text(v) => {
                3u8.hash(&mut hasher);
                v.hash(&mut hasher);
            }
            Value::Choice(v) => {
                4u8.hash(&mut hasher);
                v.hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

pub(crate) fn is_active(cx: &App) -> bool {
    cx.try_global::<FileIconService>()
        .is_some_and(|service| !service.resolved.is_empty() && service.mimes.is_some())
}

#[cfg(test)]
pub(crate) fn resolve_row(row: &flea::protocol::RowFacts, cx: &App) -> Option<SharedString> {
    resolve_file(&row.name, row.dir, row.mode, row.link.is_some(), cx)
}

/// The MIME type a plugin maps folders under.
pub(crate) const DIRECTORY: &str = "inode/directory";

/// A file's or folder's plugin icon. A folder takes the plugin's inode/directory icon, a symlink never takes one,
/// and the caller has already given a folder's own custom icon its turn.
pub(crate) fn resolve_file(
    name: &str,
    dir: bool,
    mode: u32,
    is_link: bool,
    cx: &App,
) -> Option<SharedString> {
    if is_link || crate::row::is_symlink(mode) {
        return None;
    }
    if dir {
        return resolve_mime(DIRECTORY, cx);
    }
    let (db, _) = cx.try_global::<FileIconService>()?.mimes.as_deref()?;
    let shown = flea::bytename::display(name);
    resolve_mime(db.lookup(&shown)?, cx)
}

/// The plugin icon answered for one MIME type, by exact, alias and wildcard match.
pub(crate) fn resolve_mime(mime: &str, cx: &App) -> Option<SharedString> {
    let service = cx.try_global::<FileIconService>()?;
    if service.resolved.is_empty() {
        return None;
    }
    let (_, aliases) = service.mimes.as_deref()?;
    service
        .resolved
        .resolve(mime, aliases)
        .map(|icon| SharedString::from(icon.to_owned()))
}

pub(crate) fn queue_icons(wanted: Vec<SharedString>, logical: f32, window: &Window, cx: &mut App) {
    let handle = window.window_handle();
    let watcher = cx.try_global::<FileIconService>().and_then(|service| {
        service
            .owners
            .iter()
            .find(|(win, _)| *win == handle)
            .copied()
    });
    app_icons::load_listing(wanted, logical, watcher, window, cx);
}

#[cfg(test)]
thread_local! {
    pub(crate) static CUT_VEILS: std::cell::RefCell<Option<Vec<(String, Hsla)>>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn paint_icon(
    icon: &SharedString,
    logical: f32,
    slot: Bounds<Pixels>,
    cut_ground: Option<Hsla>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if !app_icons::paint_shared(icon, logical, slot, window, cx) {
        return false;
    }
    if let Some(ground) = cut_ground {
        let veil = ground.opacity(1. - crate::list::CUT_DIM);
        #[cfg(test)]
        CUT_VEILS.with(|veils| {
            if let Some(recorded) = veils.borrow_mut().as_mut() {
                recorded.push((icon.to_string(), veil));
            }
        });
        window.paint_quad(fill(slot, veil));
    }
    true
}

pub(crate) fn register_owner(window: &Window, owner: EntityId, cx: &mut App) {
    let (inserted, active) = {
        let service = cx.default_global::<FileIconService>();
        let inserted = service.owners.insert((window.window_handle(), owner));
        let active = !service.map.is_empty();
        if !service.listening_for_close {
            service.listening_for_close = true;
            cx.on_window_closed(|cx, closed| {
                cx.default_global::<FileIconService>()
                    .owners
                    .retain(|(win, _)| win.window_id() != closed);
            })
            .detach();
        }
        (inserted, active)
    };
    if inserted && active {
        cx.notify(owner);
    }
}

#[cfg(test)]
pub(crate) fn is_owner(owner: EntityId, cx: &App) -> bool {
    cx.try_global::<FileIconService>()
        .is_some_and(|service| service.owners.iter().any(|(_, id)| *id == owner))
}

pub(super) fn notify_owners(cx: &mut App) {
    let owners: Vec<_> = cx
        .try_global::<FileIconService>()
        .map(|service| service.owners.iter().copied().collect())
        .unwrap_or_default();
    for (_, owner) in owners {
        cx.notify(owner);
    }
}

fn rebuild_resolved(service: &mut FileIconService) {
    service.resolved = match service.mimes.as_deref() {
        Some((_, aliases)) if !service.map.is_empty() => Arc::new(service.map.indexed(aliases)),
        _ => Arc::default(),
    };
}

pub(crate) fn sync_map(map: Arc<FileIcons>, cx: &mut App) {
    let (changed, load_mimes) = {
        let service = cx.default_global::<FileIconService>();
        let changed = *service.map != *map;
        if changed {
            service.map = map;
            rebuild_resolved(service);
        }
        let load = !service.map.is_empty() && service.mimes.is_none() && !service.loading_mimes;
        if load {
            service.loading_mimes = true;
        }
        (changed, load)
    };
    if load_mimes {
        let work = cx
            .background_executor()
            .spawn(async move { Arc::new((Db::load(), Aliases::load())) });
        cx.spawn(async move |cx| {
            let mimes = work.await;
            cx.update(|cx| {
                let service = cx.default_global::<FileIconService>();
                service.mimes = Some(mimes);
                service.loading_mimes = false;
                rebuild_resolved(service);
                notify_owners(cx);
            });
        })
        .detach();
    }
    if changed {
        notify_owners(cx);
    }
}

#[cfg(test)]
pub(crate) fn install_for_test(map: FileIcons, globs: &str, alias_text: &str, cx: &mut App) {
    let aliases = Aliases::from_sources([alias_text]);
    let resolved = Arc::new(map.indexed(&aliases));
    let service = cx.default_global::<FileIconService>();
    service.map = Arc::new(map);
    service.resolved = resolved;
    service.mimes = Some(Arc::new((Db::from_str(globs), aliases)));
    service.loading_mimes = false;
}

pub(crate) fn sync_host(host: &gpui::Entity<super::Host>, cx: &mut App) {
    host.update(cx, |host, cx| host.prepare("file-icons", cx));
    const GLOBAL_BUSY_LIMIT: usize = 16;
    let (wanted, merged, replies, busy_plugins, host_saturated) = {
        let host = host.read(cx);
        let wanted: Vec<(String, u64)> = host
            .plugins
            .iter()
            .filter(|p| host.healthy(p) && p.manifest.block("file-icons").is_some())
            .map(|p| {
                (
                    p.manifest.id.clone(),
                    plugin_fingerprint(&p.manifest.version, &p.settings),
                )
            })
            .collect();
        let busy: HashSet<String> = wanted
            .iter()
            .filter(|(id, _)| host.has_pending(id))
            .map(|(id, _)| id.clone())
            .collect();
        (
            wanted,
            host.file_icons(),
            host.last_file_icons.clone(),
            busy,
            host.pending_count() >= GLOBAL_BUSY_LIMIT,
        )
    };
    let wanted_ids: HashSet<&str> = wanted.iter().map(|(id, _)| id.as_str()).collect();
    let pending_in_flight: HashSet<u64> = {
        let host_ref = host.read(cx);
        cx.try_global::<FileIconService>()
            .map(|service| {
                service
                    .in_flight
                    .values()
                    .map(|&(request_id, _)| request_id)
                    .filter(|&request_id| host_ref.is_request_pending(request_id))
                    .collect()
            })
            .unwrap_or_default()
    };
    let to_fetch: Vec<(String, u64)> = {
        let service = cx.default_global::<FileIconService>();
        service
            .settled
            .retain(|id, _| wanted_ids.contains(id.as_str()));
        service
            .in_flight
            .retain(|id, _| wanted_ids.contains(id.as_str()));
        let finished: Vec<(String, u64, u64, Option<FileIconsReply>)> = service
            .in_flight
            .iter()
            .filter_map(|(id, &(request_id, fingerprint))| {
                if let Some(&(reply_id, reply)) = replies.get(id)
                    && reply_id == request_id
                {
                    return Some((id.clone(), request_id, fingerprint, Some(reply)));
                }
                if !pending_in_flight.contains(&request_id) {
                    return Some((id.clone(), request_id, fingerprint, None));
                }
                None
            })
            .collect();
        for (id, _, fingerprint, reply) in finished {
            service.in_flight.remove(&id);
            if matches!(reply, Some(FileIconsReply::Ok | FileIconsReply::Failed)) {
                service.settled.insert(id, fingerprint);
            }
        }
        if host_saturated {
            Vec::new()
        } else {
            wanted
                .into_iter()
                .filter(|(id, fingerprint)| {
                    service.settled.get(id) != Some(fingerprint)
                        && !service
                            .in_flight
                            .get(id)
                            .is_some_and(|(_, inflight_fp)| inflight_fp == fingerprint)
                        && !busy_plugins.contains(id)
                })
                .collect()
        }
    };
    for (id, fingerprint) in to_fetch {
        // Respect the plugin host's 16-worker concurrency cap per dispatch.
        if host.read(cx).pending_count() >= GLOBAL_BUSY_LIMIT {
            break;
        }
        if let Some(request_id) = host.update(cx, |host, cx| {
            host.request(
                &id,
                Json::Obj(vec![("op".into(), Json::Str("file-icons".into()))]),
                cx,
            )
        }) {
            cx.default_global::<FileIconService>()
                .in_flight
                .insert(id, (request_id, fingerprint));
        }
    }
    sync_map(merged, cx);
}

impl Shell {
    pub(crate) fn plugin_file_icons_sync(&mut self, window: &Window, cx: &mut Context<Self>) {
        register_owner(window, cx.entity_id(), cx);
        let Some(host) = self.plugins.host.clone() else {
            return;
        };
        sync_host(&host, cx);
    }
}

#[cfg(test)]
#[path = "file_icons_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "file_icons_host_tests.rs"]
mod host_tests;

#[cfg(test)]
#[path = "file_icons_views_tests.rs"]
mod views_tests;

#[cfg(test)]
#[path = "file_icons_cache_tests.rs"]
mod cache_tests;
