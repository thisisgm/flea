//! Cached MIME-to-icon mappings from `file-icons` plugins, resolved only for visible rows.
use super::menu::mime::Db;
use crate::{g2::context_menus::app_icons, state::Shell};
use flea::{
    jsondoc::Json,
    protocol::RowFacts,
    ui_logic_plugin_settings::{
        file_icons::{FileIcons, MimeAliases},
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
    mimes: Option<Arc<(Db, MimeAliases)>>,
    loading_mimes: bool,
    fetched: HashMap<String, u64>,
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
        .is_some_and(|service| !service.map.is_empty() && service.mimes.is_some())
}

pub(crate) fn resolve_row(row: &RowFacts, cx: &App) -> Option<SharedString> {
    resolve_file(&row.name, row.dir, row.mode, cx)
}

pub(crate) fn resolve_row_into(
    row: Option<&RowFacts>,
    active: bool,
    wanted: &mut Vec<String>,
    cx: &App,
) -> Option<SharedString> {
    if !active {
        return None;
    }
    let icon = row.and_then(|row| resolve_row(row, cx))?;
    wanted.push(icon.to_string());
    Some(icon)
}

pub(crate) fn resolve_file(name: &str, dir: bool, mode: u32, cx: &App) -> Option<SharedString> {
    if dir || crate::row::is_symlink(mode) {
        return None;
    }
    let service = cx.try_global::<FileIconService>()?;
    if service.map.is_empty() {
        return None;
    }
    let (db, aliases) = service.mimes.as_deref()?;
    let shown = flea::bytename::display(name);
    let mime = db.lookup(&shown)?;
    let canonical = aliases.canonical(mime);
    service
        .map
        .resolve_with_canonical(mime, canonical)
        .map(|icon| SharedString::from(icon.to_owned()))
}

pub(crate) fn queue_icons(
    wanted: impl IntoIterator<Item = String>,
    logical: f32,
    window: &Window,
    cx: &mut App,
) {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for icon in wanted {
        if !icon.is_empty() && seen.insert(icon.clone()) {
            unique.push(icon);
        }
    }
    if unique.is_empty() {
        return;
    }
    let handle = window.window_handle();
    let watcher = cx.try_global::<FileIconService>().and_then(|service| {
        service
            .owners
            .iter()
            .find(|(win, _)| *win == handle)
            .copied()
    });
    app_icons::load_for(unique, logical, watcher, window, cx);
}

pub(crate) fn paint_icon(
    icon: &str,
    logical: f32,
    slot: Bounds<Pixels>,
    cut_ground: Option<Hsla>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if !app_icons::paint(icon, logical, slot, window, cx) {
        return false;
    }
    if let Some(ground) = cut_ground {
        window.paint_quad(fill(slot, ground.opacity(1. - crate::list::CUT_DIM)));
    }
    true
}

fn register_owner(window: &Window, owner: EntityId, cx: &mut App) {
    let service = cx.default_global::<FileIconService>();
    service.owners.insert((window.window_handle(), owner));
    if !service.listening_for_close {
        service.listening_for_close = true;
        cx.on_window_closed(|cx, closed| {
            cx.default_global::<FileIconService>()
                .owners
                .retain(|(win, _)| win.window_id() != closed);
        })
        .detach();
    }
}

fn notify_owners(cx: &mut App) {
    let owners: Vec<_> = cx
        .try_global::<FileIconService>()
        .map(|service| service.owners.iter().copied().collect())
        .unwrap_or_default();
    for (_, owner) in owners {
        cx.notify(owner);
    }
}

pub(crate) fn sync_map(map: Arc<FileIcons>, cx: &mut App) {
    let (changed, load_mimes) = {
        let service = cx.default_global::<FileIconService>();
        let changed = *service.map != *map;
        service.map = map;
        let load = !service.map.is_empty() && service.mimes.is_none() && !service.loading_mimes;
        if load {
            service.loading_mimes = true;
        }
        (changed, load)
    };
    if load_mimes {
        let work = cx
            .background_executor()
            .spawn(async move { Arc::new((Db::load(), MimeAliases::load())) });
        cx.spawn(async move |cx| {
            let mimes = work.await;
            cx.update(|cx| {
                let service = cx.default_global::<FileIconService>();
                service.mimes = Some(mimes);
                service.loading_mimes = false;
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
    let service = cx.default_global::<FileIconService>();
    service.map = Arc::new(map);
    service.mimes = Some(Arc::new((
        Db::from_str(globs),
        MimeAliases::parse(alias_text),
    )));
    service.loading_mimes = false;
}

pub(crate) fn sync_host(host: &gpui::Entity<super::Host>, cx: &mut App) {
    host.update(cx, |host, cx| host.prepare("file-icons", cx));
    let (wanted, merged) = {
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
        (wanted, host.file_icons())
    };
    let to_fetch: Vec<(String, u64)> = {
        let service = cx.default_global::<FileIconService>();
        service
            .fetched
            .retain(|id, _| wanted.iter().any(|(plugin, _)| plugin == id));
        wanted
            .into_iter()
            .filter(|(id, fingerprint)| service.fetched.get(id) != Some(fingerprint))
            .collect()
    };
    for (id, fingerprint) in to_fetch {
        if host
            .update(cx, |host, cx| {
                host.request(
                    &id,
                    Json::Obj(vec![("op".into(), Json::Str("file-icons".into()))]),
                    cx,
                )
            })
            .is_some()
        {
            cx.default_global::<FileIconService>()
                .fetched
                .insert(id, fingerprint);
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
