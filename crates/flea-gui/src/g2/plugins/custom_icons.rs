//! Viewport-scoped custom icon resolution shared by List, Columns and Grid.
use super::{file_icons, menu::mime::Db};
use flea::{
    custom_icons::{self as disk, Overrides, Pack},
    mime_aliases::Aliases,
    protocol::RowFacts,
    ui_logic_file_clipboard::row_path_into,
};
use gpui::{App, Global, SharedString};
use std::sync::Arc;

mod folders;
use folders::Folders;

#[derive(Default)]
struct Service {
    overrides: Option<Overrides>,
    loading_overrides: bool,
    enabled: bool,
    selected: String,
    catalog: Option<Arc<Catalog>>,
    loading_catalog: bool,
    folders: Folders,
}

#[derive(Clone)]
pub(crate) struct Catalog {
    packs: Arc<[Pack]>,
    db: Arc<Db>,
    aliases: Arc<Aliases>,
    options: Arc<[(String, String)]>,
}

impl Global for Service {}

pub(crate) fn sync(data: &flea::jsondoc::Json, cx: &mut App) {
    let display = data.get("display");
    let on = display
        .and_then(|d| d.get("customIcons"))
        .and_then(|v| v.as_bool())
        == Some(true);
    let selected = display
        .and_then(|d| d.get("iconPack"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let service = cx.default_global::<Service>();
    service.enabled = on;
    if service.selected != selected {
        service.selected = selected.to_owned();
    }
    if !selected.is_empty() {
        catalog(cx, false);
    }
    let service = cx.default_global::<Service>();
    if !on || service.loading_overrides || service.overrides.is_some() {
        return;
    }
    service.loading_overrides = true;
    let work = cx.background_executor().spawn(async {
        disk::config()
            .and_then(|config| disk::load_overrides(&config))
            .unwrap_or_default()
    });
    cx.spawn(async move |cx| {
        let overrides = work.await;
        cx.update(|cx| {
            let service = cx.default_global::<Service>();
            service.loading_overrides = false;
            if service.overrides.is_none() && !overrides.is_empty() {
                replace_overrides(overrides, cx);
            } else if service.overrides.is_none() {
                service.overrides = Some(overrides);
            }
        });
    })
    .detach();
}

pub(crate) fn replace_overrides(overrides: Overrides, cx: &mut App) {
    let service = cx.default_global::<Service>();
    service.overrides = Some(overrides);
    service.folders.invalidate();
    file_icons::notify_owners(cx);
}

pub(crate) fn edited(path: &str, overrides: Overrides, cx: &mut App) {
    let previous = saved_value(path, cx);
    for icon in [previous.as_deref(), overrides.get(path).map(String::as_str)]
        .into_iter()
        .flatten()
    {
        crate::g2::context_menus::app_icons::invalidate(icon, cx);
    }
    replace_overrides(overrides, cx);
}

pub(crate) fn saved_value(path: &str, cx: &App) -> Option<String> {
    cx.try_global::<Service>()?
        .overrides
        .as_ref()?
        .get(path)
        .cloned()
}

pub(crate) fn catalog(cx: &mut App, refresh: bool) {
    let service = cx.default_global::<Service>();
    if service.loading_catalog || (!refresh && service.catalog.is_some()) {
        return;
    }
    service.loading_catalog = true;
    let work = cx.background_executor().spawn(async {
        let aliases = Arc::new(Aliases::load());
        let packs = disk::config()
            .map(|config| disk::discover(&config, &aliases))
            .unwrap_or_default();
        let options = packs
            .iter()
            .map(|pack| (pack.id.clone(), pack.name.clone()))
            .collect();
        Arc::new(Catalog {
            packs: packs.into(),
            aliases,
            db: Arc::new(Db::load()),
            options,
        })
    });
    cx.spawn(async move |cx| {
        let catalog = work.await;
        cx.update(|cx| {
            let service = cx.default_global::<Service>();
            service.catalog = Some(catalog);
            service.loading_catalog = false;
            file_icons::notify_owners(cx);
        });
    })
    .detach();
}

pub(crate) fn choices(cx: &App) -> Option<Arc<[(String, String)]>> {
    Some(
        cx.try_global::<Service>()?
            .catalog
            .as_ref()?
            .options
            .clone(),
    )
}

/// A frame keeps scratch space only if a visible row needs its absolute path.
pub(crate) struct Frame<'a> {
    base: Option<&'a str>,
    path: String,
    wanted: Vec<SharedString>,
    folder_paths: Vec<(String, i64)>,
    plugin: bool,
    pack: bool,
    custom: Custom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Custom {
    Off,
    Folders,
    All,
}

impl<'a> Frame<'a> {
    pub(crate) fn new(base: Option<&'a str>, cx: &App) -> Self {
        let service = cx.try_global::<Service>();
        let custom = if base.is_none() || service.is_none_or(|service| !service.enabled) {
            Custom::Off
        } else if service
            .and_then(|service| service.overrides.as_ref())
            .is_some_and(|map| !map.is_empty())
        {
            Custom::All
        } else {
            Custom::Folders
        };
        Self {
            base,
            path: String::new(),
            wanted: Vec::new(),
            folder_paths: Vec::new(),
            plugin: file_icons::is_active(cx),
            pack: base.is_some()
                && service.is_some_and(|service| {
                    !service.selected.is_empty() && service.catalog.is_some()
                }),
            custom,
        }
    }

    pub(crate) fn row(
        &mut self,
        row: Option<&RowFacts>,
        thumbnail: bool,
        cx: &mut App,
    ) -> Option<SharedString> {
        let row = row?;
        self.item(
            &row.name,
            row.dir,
            row.mode,
            row.link.is_some(),
            row.mtime,
            thumbnail,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn item(
        &mut self,
        name: &str,
        dir: bool,
        mode: u32,
        symlink: bool,
        mtime: i64,
        thumbnail: bool,
        cx: &mut App,
    ) -> Option<SharedString> {
        let link = symlink || crate::row::is_symlink(mode);
        let folder = self.custom != Custom::Off && dir && !link;
        let explicit = if self.custom == Custom::All || folder {
            let base = self.base?;
            if name.starts_with('/') {
                self.path.clear();
                self.path.push_str(name);
            } else {
                row_path_into(&mut self.path, base, name);
            }
            let saved = (self.custom == Custom::All)
                .then(|| saved_value(&self.path, cx))
                .flatten();
            saved.map(SharedString::from).or_else(|| {
                if folder && self.path.starts_with('/') {
                    self.folder_paths.push((self.path.clone(), mtime));
                    folders::lookup(&self.path, cx)
                } else {
                    None
                }
            })
        } else {
            None
        };
        let icon = if explicit.is_some() || thumbnail || link {
            explicit
        } else {
            let plugin = self
                .plugin
                .then(|| file_icons::resolve_file(name, dir, mode, link, cx))
                .flatten();
            if self.pack {
                pack_icon(name, dir, cx).map_or(plugin.clone(), |pack| {
                    Some(plugin.map_or(pack.clone(), |plugin| with_fallback(&pack, &plugin)))
                })
            } else {
                plugin
            }
        }?;
        self.wanted.push(icon.clone());
        Some(icon)
    }

    pub(crate) fn queue(self, logical: f32, window: &gpui::Window, cx: &mut App) {
        folders::frame(self.folder_paths, window.window_handle(), cx);
        file_icons::queue_icons(self.wanted, logical, window, cx);
    }
}

fn with_fallback(primary: &str, plugin: &str) -> SharedString {
    format!("{primary}\0fallback\0{plugin}").into()
}

fn pack_icon(name: &str, dir: bool, cx: &App) -> Option<SharedString> {
    let service = cx.try_global::<Service>()?;
    let catalog = service.catalog.as_ref()?;
    let pack = catalog
        .packs
        .iter()
        .find(|pack| pack.id == service.selected);
    let theme = if service.selected == "system" {
        Some("")
    } else {
        pack.and_then(|pack| pack.theme.as_deref())
    };
    let name = flea::bytename::display(name);
    let name = std::path::Path::new(name.as_ref()).file_name()?.to_str()?;
    let mut mime = None;
    let mut mime = || {
        *mime.get_or_insert_with(|| {
            if dir {
                "folder"
            } else {
                catalog
                    .db
                    .lookup(name)
                    .unwrap_or("application/octet-stream")
            }
        })
    };
    if let Some(pack) = pack {
        let asset = if dir {
            pack.folder(name)
        } else {
            pack.file_name(name)
                .or_else(|| pack.extension(name))
                .or_else(|| pack.mime(mime(), &catalog.aliases))
        };
        if let Some((asset, root)) = asset.zip(pack.root.to_str()) {
            return Some(format!("\0pack\0{root}\0{asset}").into());
        }
    }
    theme.map(|theme| themed(theme, catalog.aliases.canonical(mime())))
}

fn themed(theme: &str, mime: &str) -> SharedString {
    format!("\0theme\0{theme}\0{mime}").into()
}

// Sample: "\0theme\0\0video/mp4\0fallback\0video-plugin" carries a theme key and a plugin key.
pub(crate) fn raster_candidates(key: &str) -> (&str, Option<&str>) {
    key.split_once("\0fallback\0")
        .map_or((key, None), |(primary, fallback)| (primary, Some(fallback)))
}

pub(crate) fn refresh_folders(base: &str, cx: &mut App) {
    folders::refresh(base, cx);
}

pub(crate) fn begin_frame(window: &gpui::Window, cx: &mut App) {
    folders::frame(Vec::new(), window.window_handle(), cx);
    crate::g2::context_menus::app_icons::begin_listing_frame(window, cx);
}

#[cfg(test)]
#[path = "custom_icons/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "custom_icons/window_tests.rs"]
mod window_tests;

#[cfg(test)]
#[path = "custom_icons/plugin_folder_tests.rs"]
mod plugin_folder_tests;
