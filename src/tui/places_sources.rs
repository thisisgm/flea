//! Places, Favorites, Network and mounted Devices snapshot builder for the TUI overlay.
use super::paths::{
    collect_devices, decode_file_uri, expand_local, mount_exact_map, parse_local_bookmarks,
    parse_network_bookmarks, resolve_gio_local, shorten, userdir_glyph,
};
use super::{Entry, EntryKey, Glyph, Section, Target};
use flea::bytename::{self, ExactText as _};
use flea::jsondoc::Json;
use flea::ui_logic_device_rail::mounts as dev_mounts;
use flea::ui_logic_network_shares::rail as net_rail;
use flea::ui_logic_rail_places::{
    order::{saved_places, Shown},
    places::{record_error, stringify},
    rail::RecordError,
    userdirs,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DownloadsProbe {
    #[default]
    Unchecked,
    Present,
    Absent,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub home: Option<PathBuf>,
    pub user_dirs: String,
    pub bookmarks: String,
    pub downloads: DownloadsProbe,
    pub mountinfo: String,
    pub fstab: String,
    pub lsblk: String,
    pub gio: String,
    pub gio_paths: HashMap<String, PathBuf>,
}

impl Snapshot {
    /// Non-blocking instant snapshot using only environment variables (zero filesystem I/O).
    pub fn immediate() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        Self {
            home,
            downloads: DownloadsProbe::Absent,
            ..Self::default()
        }
    }
}

pub fn show_flags(settings: &Json) -> (bool, bool) {
    let places = settings.get("places");
    let flag = |key: &str| places.and_then(|p| p.get(key)).and_then(Json::as_bool) != Some(false);
    (flag("showDevices"), flag("showNetwork"))
}

pub fn has_network_favourite(settings: &Json) -> bool {
    saved_places(settings).favourites.iter().any(|record| {
        record
            .get("path")
            .and_then(Json::as_str)
            .is_some_and(|raw| raw.contains("://") && !raw.starts_with("file://"))
    })
}

pub fn collect(settings: &Json, snap: &Snapshot) -> Vec<Entry> {
    let saved = saved_places(settings);
    let (show_devices, show_network) = show_flags(settings);
    let mut entries = Vec::new();
    let home = snap.home.as_deref();
    let mount_map = mount_exact_map(&snap.mountinfo);

    collect_places(
        &saved.shown,
        home,
        &snap.user_dirs,
        snap.downloads,
        &mut entries,
    );
    let network_rows = collect_network_rows(snap, &mount_map);
    collect_favourites(
        &saved.favourites,
        &snap.bookmarks,
        home,
        &network_rows,
        &snap.gio_paths,
        &mut entries,
    );
    if show_network {
        for (label, detail, uri, target) in network_rows {
            let remote = uri.contains("://") && !uri.starts_with("file://");
            let key = match (!remote, &target) {
                (false, _) => EntryKey::Network(dev_mounts::normalize(&uri)),
                (true, Target::Path(path)) => EntryKey::Path(Section::Network, path.clone()),
                _ => EntryKey::Network(label.clone()),
            };
            entries.push(Entry {
                section: Section::Network,
                key,
                label_key: "",
                label,
                detail,
                glyph: Glyph::Network,
                target,
            });
        }
    }
    if show_devices {
        collect_devices(snap, home, &mount_map, &mut entries);
    }
    entries
}

pub(super) fn path_entry(
    section: Section,
    label_key: &'static str,
    label: String,
    detail: String,
    glyph: Glyph,
    path: PathBuf,
) -> Entry {
    Entry {
        section,
        key: EntryKey::Path(section, path.clone()),
        label_key,
        label,
        detail,
        glyph,
        target: Target::Path(path),
    }
}

fn collect_places(
    shown: &Shown,
    home: Option<&Path>,
    user_dirs_text: &str,
    downloads: DownloadsProbe,
    entries: &mut Vec<Entry>,
) {
    if shown.home
        && let Some(home) = home
    {
        let home_exact = home.exact_text();
        entries.push(path_entry(
            Section::Places,
            "places.row.home",
            String::new(),
            "~".into(),
            Glyph::Home,
            home.to_path_buf(),
        ));
        let mut seen = HashSet::from([home.to_path_buf()]);
        let mut has_downloads = false;
        for dir in userdirs::user_dirs(user_dirs_text, &home_exact) {
            let path = bytename::exact(&dir.path);
            if !seen.insert(path.clone()) {
                continue;
            }
            has_downloads |= dir.label_key == "places.row.downloads";
            let detail = shorten(&path, Some(home));
            entries.push(path_entry(
                Section::Places,
                dir.label_key,
                bytename::display(&dir.label).into_owned(),
                detail,
                userdir_glyph(dir.label_key),
                path,
            ));
        }
        let fallback_downloads = home.join("Downloads");
        let show_fallback = match downloads {
            DownloadsProbe::Present => true,
            DownloadsProbe::Absent => false,
            DownloadsProbe::Unchecked => user_dirs_text.trim().is_empty(),
        };
        if !has_downloads && show_fallback && seen.insert(fallback_downloads.clone()) {
            entries.push(path_entry(
                Section::Places,
                "places.row.downloads",
                String::new(),
                "~/Downloads".into(),
                Glyph::Download,
                fallback_downloads,
            ));
        }
    }
    if shown.trash {
        entries.push(Entry {
            section: Section::Places,
            key: EntryKey::Trash,
            label_key: "places.row.trash",
            label: String::new(),
            detail: String::new(),
            glyph: Glyph::Trash,
            target: Target::Trash,
        });
    }
}

fn collect_favourites(
    records: &[Json],
    bookmarks: &str,
    home: Option<&Path>,
    network_rows: &[(String, String, String, Target)],
    gio_paths: &HashMap<String, PathBuf>,
    entries: &mut Vec<Entry>,
) {
    if records.is_empty() {
        for (label, path) in parse_local_bookmarks(bookmarks) {
            if entries
                .iter()
                .any(|e| matches!(&e.target, Target::Path(existing) if existing == &path))
            {
                continue;
            }
            let detail = shorten(&path, home);
            entries.push(path_entry(
                Section::Favorites,
                "",
                label,
                detail,
                Glyph::Favorite,
                path,
            ));
        }
        return;
    }
    for record in records {
        let label = match record.get("label").and_then(Json::as_str) {
            Some(text) => bytename::display(text).into_owned(),
            None => bytename::display(&stringify(record)).into_owned(),
        };
        let label_key = if label.is_empty() {
            "places.favorite.invalid_label"
        } else {
            ""
        };
        let raw_path = record.get("path").and_then(Json::as_str).unwrap_or("");
        let (target, detail, glyph) =
            classify_favourite(record, &label, raw_path, home, network_rows, gio_paths);
        entries.push(Entry {
            section: Section::Favorites,
            key: EntryKey::Favorite {
                label: label.clone(),
                raw_path: raw_path.to_owned(),
            },
            label_key,
            label,
            detail,
            glyph,
            target,
        });
    }
}

fn classify_favourite(
    record: &Json,
    label: &str,
    raw_path: &str,
    home: Option<&Path>,
    network_rows: &[(String, String, String, Target)],
    gio_paths: &HashMap<String, PathBuf>,
) -> (Target, String, Glyph) {
    let valid_label = record
        .get("label")
        .and_then(Json::as_str)
        .is_some_and(|s| !flea::ui_logic_rail_places::js_trim(s).is_empty());
    let exact_local = record.as_object().is_some()
        && valid_label
        && !raw_path.is_empty()
        && (raw_path.starts_with('/') || raw_path == "~" || raw_path.starts_with("~/"))
        && !bytename::is_refused(raw_path)
        && !bytename::display(raw_path).chars().any(char::is_control);
    if exact_local {
        return match expand_local(raw_path, home) {
            Some(path) => {
                let detail = shorten(&path, home);
                (Target::Path(path), detail, Glyph::Favorite)
            }
            None => invalid_fav(label, raw_path, RecordError::InvalidPath),
        };
    }
    if let Some(reason) = record_error(record) {
        return invalid_fav(label, raw_path, reason);
    }
    if let Some(rest) = raw_path.strip_prefix("file://") {
        return match decode_file_uri(rest) {
            Some(path) => {
                let detail = shorten(&path, home);
                (Target::Path(path), detail, Glyph::Favorite)
            }
            None => invalid_fav(label, raw_path, RecordError::InvalidPath),
        };
    }
    let normalized = dev_mounts::normalize(raw_path);
    if let Some((_, detail, _, Target::Path(path))) =
        network_rows.iter().find(|(_, detail, uri, target)| {
            matches!(target, Target::Path(_))
                && (dev_mounts::normalize(uri) == normalized
                    || dev_mounts::normalize(detail) == normalized)
        })
    {
        return (Target::Path(path.clone()), detail.clone(), Glyph::Network);
    }
    if let Some(local) = resolve_gio_local(raw_path, gio_paths) {
        let detail = shorten(&local, home);
        return (Target::Path(local), detail, Glyph::Network);
    }
    (
        Target::Network(raw_path.to_owned()),
        bytename::display(raw_path).into_owned(),
        Glyph::Network,
    )
}

fn invalid_fav(label: &str, raw_path: &str, reason: RecordError) -> (Target, String, Glyph) {
    (
        Target::Invalid {
            label: label.to_owned(),
            reason,
        },
        bytename::display(raw_path).into_owned(),
        Glyph::Favorite,
    )
}

fn collect_network_rows(
    snap: &Snapshot,
    mount_map: &HashMap<String, PathBuf>,
) -> Vec<(String, String, String, Target)> {
    let marks = parse_network_bookmarks(&snap.bookmarks);
    let mut out = Vec::new();
    let (mut seen_paths, mut seen_uris) = (HashSet::new(), HashSet::new());
    for row in net_rail::rebuild(&snap.gio, &marks, &snap.mountinfo, &snap.fstab) {
        if !row.mounted {
            continue;
        }
        if !row.path.is_empty() {
            let path = mount_map
                .get(&row.path)
                .cloned()
                .unwrap_or_else(|| bytename::exact(&row.path));
            if seen_paths.insert(path.clone()) {
                let detail = shorten(&path, snap.home.as_deref());
                out.push((
                    bytename::display(&row.label).into_owned(),
                    detail,
                    row.uri,
                    Target::Path(path),
                ));
            }
        } else if !row.uri.is_empty() {
            let norm = dev_mounts::normalize(&row.uri);
            if let Some(local) = resolve_gio_local(&row.uri, &snap.gio_paths) {
                if seen_paths.insert(local.clone()) && seen_uris.insert(norm) {
                    let detail = shorten(&local, snap.home.as_deref());
                    out.push((
                        bytename::display(&row.label).into_owned(),
                        detail,
                        row.uri,
                        Target::Path(local),
                    ));
                }
            } else if seen_uris.insert(norm) {
                let detail = bytename::display(&row.uri).into_owned();
                out.push((
                    bytename::display(&row.label).into_owned(),
                    detail,
                    row.uri.clone(),
                    Target::Network(row.uri),
                ));
            }
        }
    }
    out
}
