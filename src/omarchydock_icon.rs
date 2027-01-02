use super::record::{capture_version, path_error};
use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use crate::defaults::DESKTOP_ID;
use crate::jsondoc;
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use crate::userfile::{
    data_home, remove_file_versioned, replace_file_versioned, FileVersion, VersionError,
};
use flea::omarchydock::{dock_id, is_default_file_manager};
use fmt::{desktop_entry_icon, has_leading_mark, strip_route_a, strip_route_b};
#[cfg(test)]
pub(super) use fmt::{is_valid_icon, ICON_MARK};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[path = "omarchydock_icon_fmt.rs"]
mod fmt;

const DESKTOP_REL: &str = "applications/com.thisisgm.flea.desktop";
const PACKAGED_DESKTOP: &str = include_str!("../packaging/com.thisisgm.flea.desktop");
pub(super) const DESKTOP_BASE_MAX: u64 = 64 * 1024;
const DESKTOP_MARKED_MAX: u64 = DESKTOP_BASE_MAX + 512;
const MANIFEST_MAX: u64 = 256 * 1024;

#[derive(Clone, Debug)]
pub(super) struct IconSite {
    pub(super) data_home: PathBuf,
    pub(super) system_data_dirs: Vec<PathBuf>,
}

impl IconSite {
    pub(super) fn user() -> Result<Self, String> {
        Ok(Self {
            data_home: data_home()?,
            system_data_dirs: system_data_dirs_from(std::env::var_os("XDG_DATA_DIRS")),
        })
    }

    pub(super) fn target_desktop(&self) -> PathBuf {
        self.data_home.join("applications").join(DESKTOP_ID)
    }

    pub(super) fn data_dir(&self) -> PathBuf {
        self.data_home.join("flea")
    }

    fn manifest_path(&self) -> PathBuf {
        self.data_dir().join("desktop-files.json")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum IconRelease {
    Removed,
    Restored,
    None,
}

enum ReadRegular {
    Missing,
    NotRegular,
    TooLarge,
    InvalidUtf8,
    Regular(String, fs::Metadata),
}

enum LoadedRegular {
    Missing,
    Foreign,
    Regular(String, FileVersion),
}

fn system_data_dirs_from(raw: Option<OsString>) -> Vec<PathBuf> {
    match raw.filter(|v| !v.is_empty()) {
        Some(val) => std::env::split_paths(&val)
            .filter(|d| !d.as_os_str().is_empty())
            .collect(),
        None => vec![
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ],
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn is_missing_err(e: &std::io::Error) -> bool {
    e.kind() == ErrorKind::NotFound || e.raw_os_error() == Some(libc::ENOTDIR)
}

fn lock_data_dir_before(
    dir: &Path,
    deadline: Instant,
    held_state_id: Option<(u64, u64)>,
) -> Result<Option<File>, String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(None),
        Err(e) if is_missing_err(&e) => return Ok(None),
        Err(e) => return Err(path_error(dir, "locked", &e)),
    }
    let file = match File::options()
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .read(true)
        .open(dir)
    {
        Ok(file) => file,
        Err(e) if is_missing_err(&e) || e.raw_os_error() == Some(libc::ELOOP) => return Ok(None),
        Err(e) => return Err(path_error(dir, "locked", &e)),
    };
    let meta = file.metadata().map_err(|e| path_error(dir, "locked", &e))?;
    if !meta.is_dir() || held_state_id == Some((meta.dev(), meta.ino())) {
        return Ok(None);
    }
    super::super::lock_file_before(&file, deadline).map_err(|e| path_error(dir, "locked", &e))?;
    Ok(Some(file))
}

fn read_regular_with_meta(path: &Path, limit: u64, follow: bool) -> Result<ReadRegular, String> {
    let stat = if follow {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    };
    match stat {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Ok(ReadRegular::NotRegular),
        Err(e) if is_missing_err(&e) => return Ok(ReadRegular::Missing),
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Ok(ReadRegular::NotRegular),
        Err(e) => return Err(path_error(path, "read", &e)),
    }
    let flags = if follow { 0 } else { O_NOFOLLOW };
    let (file, meta) = match open_if_regular_with_meta(path, flags) {
        Ok(pair) => pair,
        Err(e) if is_missing_err(&e) => return Ok(ReadRegular::Missing),
        Err(e) if e.kind() == ErrorKind::InvalidInput || e.raw_os_error() == Some(libc::ELOOP) => {
            return Ok(ReadRegular::NotRegular);
        }
        Err(e) => return Err(path_error(path, "read", &e)),
    };
    if meta.len() > limit {
        return Ok(ReadRegular::TooLarge);
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    let read = file
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| path_error(path, "read", &e))?;
    if read as u64 > limit {
        return Ok(ReadRegular::TooLarge);
    }
    match String::from_utf8(buf) {
        Ok(text) => Ok(ReadRegular::Regular(text, meta)),
        Err(_) => Ok(ReadRegular::InvalidUtf8),
    }
}

fn load_target_regular(path: &Path) -> Result<LoadedRegular, String> {
    match read_regular_with_meta(path, DESKTOP_MARKED_MAX, false)? {
        ReadRegular::Missing => Ok(LoadedRegular::Missing),
        ReadRegular::NotRegular | ReadRegular::TooLarge | ReadRegular::InvalidUtf8 => {
            Ok(LoadedRegular::Foreign)
        }
        ReadRegular::Regular(text, meta) => {
            let version = capture_version(path, &meta)?;
            Ok(LoadedRegular::Regular(text, version))
        }
    }
}

fn manifest_desktop_digest(site: &IconSite) -> Result<Option<String>, String> {
    let ReadRegular::Regular(text, _) =
        read_regular_with_meta(&site.manifest_path(), MANIFEST_MAX, false)?
    else {
        return Ok(None);
    };
    let Ok(doc) = jsondoc::parse(&text) else {
        return Ok(None);
    };
    let Some(digest) = doc.get(DESKTOP_REL).and_then(|v| v.as_str()) else {
        return Ok(None);
    };
    Ok((digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    .then(|| digest.to_string()))
}

fn resolve_replaced_icon(site: &IconSite, replaced: &str) -> Option<String> {
    let id = dock_id(replaced);
    if !is_default_file_manager(id) {
        return None;
    }
    let rel = format!("applications/{id}.desktop");
    for dir in std::iter::once(&site.data_home).chain(&site.system_data_dirs) {
        match read_regular_with_meta(&dir.join(&rel), DESKTOP_BASE_MAX, true) {
            Ok(ReadRegular::Missing) => continue,
            Ok(ReadRegular::Regular(text, _)) => {
                return Some(desktop_entry_icon(&text).unwrap_or(id).to_string());
            }
            _ => return Some(id.to_string()),
        }
    }
    Some(id.to_string())
}

fn matches_packaged_base(site: &IconSite, target: &Path, restored: &str) -> Result<bool, String> {
    if restored.len() as u64 > DESKTOP_BASE_MAX {
        return Ok(false);
    }
    if restored == PACKAGED_DESKTOP {
        return Ok(true);
    }
    let target_id = fs::symlink_metadata(target)
        .ok()
        .map(|m| (m.dev(), m.ino()));
    for dir in &site.system_data_dirs {
        let candidate = dir.join(DESKTOP_REL);
        if candidate == target {
            continue;
        }
        if let Ok(ReadRegular::Regular(text, meta)) =
            read_regular_with_meta(&candidate, DESKTOP_BASE_MAX, true)
        {
            if target_id == Some((meta.dev(), meta.ino())) || has_leading_mark(&text) {
                continue;
            }
            if text == restored {
                return Ok(true);
            }
        }
    }
    Ok(manifest_desktop_digest(site)?
        .is_some_and(|expected| sha256_hex(restored.as_bytes()) == expected))
}

fn map_version_err(path: &Path, action: &str, err: VersionError) -> String {
    match err {
        VersionError::Conflict(msg) => {
            format!("dock: could not {action} {}: {msg}", shown_path(path))
        }
        VersionError::Io(msg) => format!("dock: {msg}"),
    }
}

pub(super) fn release_icon_override(
    site: &IconSite,
    replaced: Option<&str>,
    deadline: Instant,
    state_lock_id: Option<(u64, u64)>,
) -> Result<IconRelease, String> {
    let Some(expected_icon) = replaced.and_then(|id| resolve_replaced_icon(site, id)) else {
        return Ok(IconRelease::None);
    };
    let target = site.target_desktop();
    let _data_lock = lock_data_dir_before(&site.data_dir(), deadline, state_lock_id)?;
    match load_target_regular(&target)? {
        LoadedRegular::Missing | LoadedRegular::Foreign => Ok(IconRelease::None),
        LoadedRegular::Regular(text, version) if has_leading_mark(&text) => {
            let Some((restored, icon)) = strip_route_a(&text) else {
                return Ok(IconRelease::None);
            };
            if icon != expected_icon || !matches_packaged_base(site, &target, &restored)? {
                return Ok(IconRelease::None);
            }
            remove_file_versioned(&target, &version)
                .map_err(|e| map_version_err(&target, "remove", e))?;
            if let Some(dir) = target.parent()
                && fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
            {
                let _ = fs::remove_dir(dir);
            }
            Ok(IconRelease::Removed)
        }
        LoadedRegular::Regular(text, version) => {
            let Some((restored, icon)) = strip_route_b(&text) else {
                return Ok(IconRelease::None);
            };
            if restored.len() as u64 > DESKTOP_BASE_MAX
                || icon != expected_icon
                || !manifest_desktop_digest(site)?
                    .is_some_and(|expected| sha256_hex(restored.as_bytes()) == expected)
            {
                return Ok(IconRelease::None);
            }
            replace_file_versioned(&target, &version, &restored, None)
                .map_err(|e| map_version_err(&target, "replace", e))?;
            Ok(IconRelease::Restored)
        }
    }
}

pub(super) fn format_release_status(base: String, release: IconRelease) -> String {
    match release {
        IconRelease::None => base,
        IconRelease::Removed => format!("{base}; removed desktop icon override"),
        IconRelease::Restored => format!("{base}; restored desktop icon"),
    }
}
