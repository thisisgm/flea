// Symlink identity, manifest parsing, locking, stash I/O, and settled-state fingerprints for shadows.
use super::store::{check_existing_dir, icon_err, StatePath};
use super::templates::{inspect_regular_hash, template_hash, Scratch, TemplateHash};
use super::{Site, FILE_MAX, FILE_MODE, RECORD_MAX};
use crate::backend::regfile::open_if_regular_with_meta;
use crate::jsondoc;
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

pub(super) const SHADOW_DIR: &str = "shadowed-icons";
pub(super) const UNRENDERED: &str = "shadow-settled.txt";
const UNRENDERED_MARK: &str = "# Written by Flea to record Omarchy icon names left static.";
pub(super) const MANIFEST_REL: &str = "flea/desktop-files.json";
const MANIFEST_MAX: u64 = 256 * 1024;
const REVISION_MAX: u64 = 4096;

pub(super) const HICOLOR_ICONS: [(&str, &str, &[u8]); 2] = [
    (
        "com.thisisgm.flea.svg",
        "icons/hicolor/scalable/apps/com.thisisgm.flea.svg",
        include_bytes!("../packaging/com.thisisgm.flea.svg"),
    ),
    (
        "com.thisisgm.flea-logo.svg",
        "icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg",
        include_bytes!("../packaging/com.thisisgm.flea-logo.svg"),
    ),
];

pub(super) enum ManifestState {
    Present(BTreeMap<&'static str, String>),
    Missing,
    Unreadable,
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) enum ThemeSetRead {
    Missing,
    Empty,
    Dir,
    Named { raw: String, normalized: String },
    Unreadable,
}

pub(super) fn is_missing_err(e: &std::io::Error) -> bool {
    e.kind() == ErrorKind::NotFound || e.raw_os_error() == Some(libc::ENOTDIR)
}

pub(super) fn normalize_icon_set_name(raw: &str) -> String {
    raw.trim().to_lowercase().replace(' ', "-")
}

pub(super) fn read_set_name_file(path: &Path, follow: bool) -> ThemeSetRead {
    let lmeta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if is_missing_err(&e) => return ThemeSetRead::Missing,
        Err(_) => return ThemeSetRead::Unreadable,
    };
    let meta = if follow && lmeta.file_type().is_symlink() {
        match fs::metadata(path) {
            Ok(meta) => meta,
            Err(_) => return ThemeSetRead::Unreadable,
        }
    } else {
        lmeta
    };
    if meta.is_dir() {
        return ThemeSetRead::Dir;
    }
    if !meta.is_file() || meta.len() > REVISION_MAX {
        return ThemeSetRead::Unreadable;
    }
    let flags = if follow { 0 } else { O_NOFOLLOW };
    let Some(text) = read_small_text_with_flags(path, flags) else {
        return ThemeSetRead::Unreadable;
    };
    let raw = text.trim();
    if raw.is_empty() {
        ThemeSetRead::Empty
    } else {
        ThemeSetRead::Named {
            raw: raw.to_string(),
            normalized: normalize_icon_set_name(raw),
        }
    }
}

pub(super) fn read_theme_unpacked_icons(site: &Site) -> ThemeSetRead {
    let Some(current_dir) = site.set_name.parent() else {
        return ThemeSetRead::Missing;
    };
    let theme = current_dir.join("theme");
    if let Ok(meta) = fs::symlink_metadata(&theme)
        && meta.file_type().is_symlink()
        && fs::metadata(&theme).is_err()
    {
        return ThemeSetRead::Unreadable;
    }
    read_set_name_file(&theme.join("unpacked/icons"), true)
}

pub(super) fn lock_data_dir_before(
    data_home: &Path,
    deadline: Instant,
    state_lock: &File,
) -> Result<Option<File>, String> {
    let dir = data_home.join("flea");
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(None),
        Err(e) if is_missing_err(&e) => return Ok(None),
        Err(e) => return Err(icon_err(&dir, "locked", &e)),
    }
    let file = match File::options()
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .read(true)
        .open(&dir)
    {
        Ok(file) => file,
        Err(e) if is_missing_err(&e) || e.raw_os_error() == Some(libc::ELOOP) => return Ok(None),
        Err(e) => return Err(icon_err(&dir, "locked", &e)),
    };
    let meta = file.metadata().map_err(|e| icon_err(&dir, "locked", &e))?;
    let state_id = state_lock.metadata().ok().map(|m| (m.dev(), m.ino()));
    if !meta.is_dir() || state_id == Some((meta.dev(), meta.ino())) {
        return Ok(None);
    }
    super::super::lock_file_before(&file, deadline).map_err(|e| icon_err(&dir, "locked", &e))?;
    Ok(Some(file))
}

pub(super) fn read_regular_capped(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > FILE_MAX {
        return None;
    }
    let (file, meta) = open_if_regular_with_meta(path, O_NOFOLLOW).ok()?;
    if meta.len() > FILE_MAX {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let read = file.take(FILE_MAX + 1).read_to_end(&mut bytes).ok()?;
    (read as u64 <= FILE_MAX).then_some(bytes)
}

pub(super) fn write_stash(dir: &StatePath, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    if !check_existing_dir(&dir.anchored)? {
        fs::create_dir(&dir.anchored).map_err(|e| icon_err(&dir.shown, "created", &e))?;
    }
    let scratch = Scratch::new(&dir.anchored, &dir.shown)?;
    let staged = scratch.0.join("replacement");
    let dest = dir.anchored.join(name);
    let shown = dir.shown.join(name);
    File::options()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(&staged)
        .map_err(|e| icon_err(&shown, "written", &e))?
        .write_all(bytes)
        .map_err(|e| icon_err(&shown, "written", &e))?;
    fs::rename(&staged, &dest).map_err(|e| icon_err(&shown, "written", &e))?;
    Ok(dest)
}

pub(super) fn has_stashed_icons(state_dir: &Path) -> bool {
    let dir = state_dir.join(SHADOW_DIR);
    HICOLOR_ICONS
        .iter()
        .any(|(name, _, _)| dir.join(name).symlink_metadata().is_ok())
}

pub(super) fn read_manifest_icon_digests(data_home: &Path) -> ManifestState {
    let manifest = data_home.join(MANIFEST_REL);
    match fs::symlink_metadata(&manifest) {
        Ok(meta) if meta.is_file() && meta.len() <= MANIFEST_MAX => {}
        Ok(_) => return ManifestState::Unreadable,
        Err(e) if is_missing_err(&e) => return ManifestState::Missing,
        Err(_) => return ManifestState::Unreadable,
    }
    let Ok((file, meta)) = open_if_regular_with_meta(&manifest, O_NOFOLLOW) else {
        return ManifestState::Unreadable;
    };
    if meta.len() > MANIFEST_MAX {
        return ManifestState::Unreadable;
    }
    let mut text = String::new();
    let Ok(read) = file.take(MANIFEST_MAX + 1).read_to_string(&mut text) else {
        return ManifestState::Unreadable;
    };
    if read as u64 > MANIFEST_MAX {
        return ManifestState::Unreadable;
    }
    let Ok(doc) = jsondoc::parse(&text) else {
        return ManifestState::Unreadable;
    };
    if doc.as_object().is_none() {
        return ManifestState::Unreadable;
    }
    let mut map = BTreeMap::new();
    for (name, rel, _) in HICOLOR_ICONS {
        if let Some(val) = doc.get(rel) {
            let Some(digest) = val.as_str().filter(|s| is_sha256_hex(s)) else {
                return ManifestState::Unreadable;
            };
            map.insert(name, digest.to_string());
        }
    }
    ManifestState::Present(map)
}

fn clean_no_parent_dir(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => return None,
            other => out.push(other),
        }
    }
    Some(out)
}

pub(super) fn is_omarchy_icon_symlink(target: &Path, expected_target: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return false;
    };
    if !meta.file_type().is_symlink() {
        return false;
    }
    let Ok(raw_link) = fs::read_link(target) else {
        return false;
    };
    let Some(expected) = clean_no_parent_dir(expected_target) else {
        return false;
    };
    let Some(clean_link) = clean_no_parent_dir(&raw_link) else {
        return false;
    };
    let resolved = if clean_link.is_absolute() {
        clean_link
    } else {
        let Some(parent) = target.parent().and_then(clean_no_parent_dir) else {
            return false;
        };
        parent.join(clean_link)
    };
    resolved == expected
}

pub(super) fn unlink_omarchy_icon_symlink(
    target: &Path,
    expected_target: &Path,
) -> Result<bool, String> {
    if !is_omarchy_icon_symlink(target, expected_target) {
        return Ok(false);
    }
    match fs::remove_file(target) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(icon_err(target, "removed", &e)),
    }
}

pub(super) fn has_any_omarchy_icon_symlink(site: &Site) -> bool {
    HICOLOR_ICONS.iter().any(|(name, rel, _)| {
        is_omarchy_icon_symlink(
            &site.data_home.join(rel),
            &site.omarchy_icons_dir.join(name),
        )
    })
}

fn read_small_text_with_flags(path: &Path, flags: i32) -> Option<String> {
    let (file, meta) = open_if_regular_with_meta(path, flags).ok()?;
    if meta.len() > REVISION_MAX {
        return None;
    }
    let mut text = String::new();
    let read = file.take(REVISION_MAX + 1).read_to_string(&mut text).ok()?;
    (read as u64 <= REVISION_MAX).then_some(text)
}

fn read_small_text(path: &Path) -> Option<String> {
    read_small_text_with_flags(path, O_NOFOLLOW)
}

pub(super) fn theme_unpacked_icons(site: &Site) -> Option<String> {
    match read_theme_unpacked_icons(site) {
        ThemeSetRead::Named { normalized, .. } => Some(normalized),
        _ => None,
    }
}

pub(super) fn icon_fingerprint(
    site: &Site,
    active_set: &str,
    name: &str,
    manifest_digest: &str,
) -> String {
    let current_dir = site.set_name.parent();
    let revision = current_dir
        .and_then(|d| read_small_text(&d.join("icons.revision")))
        .unwrap_or_default();
    let theme_icons = theme_unpacked_icons(site).unwrap_or_default();
    let theme = current_dir
        .map(|d| d.join("theme"))
        .map(|p| match fs::read_link(&p) {
            Ok(target) => format!("link:{}", target.to_string_lossy()),
            Err(_) => match fs::symlink_metadata(&p) {
                Ok(m) => format!("meta:{}:{}:{}", m.dev(), m.ino(), m.mtime()),
                Err(_) => "missing".to_string(),
            },
        })
        .unwrap_or_default();
    let tpl_path = site.user_root.join(active_set).join(format!("{name}.tpl"));
    let tpl_state = match inspect_regular_hash(&tpl_path) {
        Ok(TemplateHash::Regular(h)) => format!("reg:{h}"),
        Ok(TemplateHash::Missing) => "missing".to_string(),
        Ok(TemplateHash::Custom) => "custom".to_string(),
        Err(_) => "other".to_string(),
    };
    let user_svg = site
        .user_root
        .join(active_set)
        .join(name)
        .symlink_metadata()
        .is_ok();
    let shipped_base = site.omarchy_root.join("icons").join(active_set);
    let upstream =
        shipped_base.join(format!("{name}.tpl")).is_file() || shipped_base.join(name).is_file();
    let payload = format!(
        "{active_set}\n{name}\n{manifest_digest}\n{revision}\n{theme}\n{theme_icons}\n{tpl_state}\n{user_svg}\n{upstream}"
    );
    template_hash(payload.as_bytes())
}

pub(super) fn read_unrendered(state_dir: &Path) -> BTreeMap<String, String> {
    let path = state_dir.join(UNRENDERED);
    let Ok((file, meta)) = open_if_regular_with_meta(&path, O_NOFOLLOW) else {
        return BTreeMap::new();
    };
    if meta.len() > RECORD_MAX {
        return BTreeMap::new();
    }
    let mut text = String::new();
    if file.take(RECORD_MAX + 1).read_to_string(&mut text).is_err()
        || text.len() as u64 > RECORD_MAX
    {
        return BTreeMap::new();
    }
    let mut lines = text.split_terminator('\n');
    if lines.next() != Some(UNRENDERED_MARK) {
        return BTreeMap::new();
    }
    let mut map = BTreeMap::new();
    for line in lines {
        if let Some((name, fp)) = line.split_once(' ')
            && HICOLOR_ICONS.iter().any(|(known, _, _)| *known == name)
            && is_sha256_hex(fp)
        {
            map.insert(name.to_string(), fp.to_string());
        }
    }
    map
}

pub(super) fn store_unrendered(
    path: &StatePath,
    entries: &BTreeMap<String, String>,
) -> Result<(), String> {
    if entries.is_empty() {
        return path.clear();
    }
    super::store::store_entries(path, UNRENDERED_MARK, entries, true)
}
