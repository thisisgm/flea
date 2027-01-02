use super::record::{capture_version, path_error};
use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use crate::defaults::DESKTOP_ID;
use crate::jsondoc;
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use crate::userfile::{
    create_file_versioned, data_home, remove_file_versioned, replace_file_versioned, FileVersion,
    VersionError,
};
use flea::omarchydock::dock_id;
use fmt::{
    apply_route_a as fmt_route_a, apply_route_b as fmt_route_b, desktop_entry_icon as parse_icon,
    has_leading_mark, strip_route_b, DEFAULT_ICON,
};
#[cfg(test)]
pub(super) use fmt::{apply_route_a, apply_route_b, desktop_entry_icon, is_valid_icon, ICON_MARK};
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
pub(super) const DESKTOP_BASE_MAX: u64 = 64 * 1024;
const DESKTOP_MARKED_MAX: u64 = DESKTOP_BASE_MAX + 512;
const MANIFEST_MAX: u64 = 64 * 1024;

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
pub(super) enum IconClaim {
    Applied(String),
    Unchanged,
    Skipped,
    Foreign(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum IconRelease {
    Removed,
    Restored,
    None,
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

enum ReadRegular {
    Missing,
    NotRegular,
    TooLarge(fs::Metadata),
    InvalidUtf8,
    Regular(String, fs::Metadata),
}

fn is_missing_err(e: &std::io::Error) -> bool {
    e.kind() == ErrorKind::NotFound || e.raw_os_error() == Some(libc::ENOTDIR)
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
        return Ok(ReadRegular::TooLarge(meta));
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    let read = file
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| path_error(path, "read", &e))?;
    if read as u64 > limit {
        return Ok(ReadRegular::TooLarge(meta));
    }
    match String::from_utf8(buf) {
        Ok(text) => Ok(ReadRegular::Regular(text, meta)),
        Err(_) => Ok(ReadRegular::InvalidUtf8),
    }
}

fn load_target_regular(path: &Path) -> Result<LoadedRegular, String> {
    match read_regular_with_meta(path, DESKTOP_MARKED_MAX, false)? {
        ReadRegular::Missing => Ok(LoadedRegular::Missing),
        ReadRegular::NotRegular | ReadRegular::TooLarge(_) | ReadRegular::InvalidUtf8 => {
            Ok(LoadedRegular::Foreign)
        }
        ReadRegular::Regular(text, meta) => {
            let version = capture_version(path, &meta)?;
            Ok(LoadedRegular::Regular(text, version))
        }
    }
}

fn manifest_desktop_digest(site: &IconSite) -> Option<String> {
    let ReadRegular::Regular(text, _) =
        read_regular_with_meta(&site.manifest_path(), MANIFEST_MAX, false).ok()?
    else {
        return None;
    };
    let doc = jsondoc::parse(&text).ok()?;
    let digest = doc.get(DESKTOP_REL)?.as_str()?;
    (digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    .then(|| digest.to_string())
}

pub(super) fn resolve_replaced_icon(site: &IconSite, replaced: &str) -> String {
    let id = dock_id(replaced);
    let rel = format!("applications/{id}.desktop");
    for dir in std::iter::once(&site.data_home).chain(&site.system_data_dirs) {
        let candidate = dir.join(&rel);
        match read_regular_with_meta(&candidate, DESKTOP_BASE_MAX, true) {
            Ok(ReadRegular::Missing) => continue,
            Ok(ReadRegular::Regular(text, _)) => {
                return parse_icon(&text).unwrap_or(id).to_string();
            }
            Ok(ReadRegular::NotRegular | ReadRegular::TooLarge(_) | ReadRegular::InvalidUtf8)
            | Err(_) => return id.to_string(),
        }
    }
    id.to_string()
}

fn read_packaged_flea_desktop(site: &IconSite, target: &Path) -> Result<Option<String>, String> {
    let target_id = fs::symlink_metadata(target)
        .ok()
        .map(|m| (m.dev(), m.ino()));
    for dir in &site.system_data_dirs {
        let candidate = dir.join(DESKTOP_REL);
        if candidate == target {
            continue;
        }
        match read_regular_with_meta(&candidate, DESKTOP_MARKED_MAX, true)? {
            ReadRegular::Regular(text, meta)
                if target_id == Some((meta.dev(), meta.ino())) || has_leading_mark(&text) =>
            {
                continue;
            }
            ReadRegular::Regular(text, _) if text.len() as u64 <= DESKTOP_BASE_MAX => {
                return Ok(Some(text));
            }
            ReadRegular::TooLarge(meta) if target_id == Some((meta.dev(), meta.ino())) => continue,
            ReadRegular::Regular(_, _) | ReadRegular::TooLarge(_) => {
                return Err(format!(
                    "dock: {} could not be read: larger than {DESKTOP_BASE_MAX} bytes",
                    shown_path(&candidate)
                ));
            }
            ReadRegular::InvalidUtf8 => {
                return Err(format!(
                    "dock: {} could not be read: not valid UTF-8",
                    shown_path(&candidate)
                ));
            }
            ReadRegular::Missing | ReadRegular::NotRegular => {}
        }
    }
    Ok(None)
}

fn map_version_err(path: &Path, action: &str, err: VersionError) -> String {
    match err {
        VersionError::Conflict(msg) => {
            format!("dock: could not {action} {}: {msg}", shown_path(path))
        }
        VersionError::Io(msg) => format!("dock: {msg}"),
    }
}

fn route_a_want(site: &IconSite, target: &Path, icon: &str) -> Result<Option<String>, String> {
    let Some(packaged) = read_packaged_flea_desktop(site, target)? else {
        return Ok(None);
    };
    let Some(want) = fmt_route_a(&packaged, icon) else {
        return Err(format!(
            "dock: packaged {DESKTOP_ID} does not contain Icon={DEFAULT_ICON}"
        ));
    };
    if want.len() as u64 > DESKTOP_MARKED_MAX {
        return Err(format!(
            "dock: {} would exceed {DESKTOP_MARKED_MAX} bytes",
            shown_path(target)
        ));
    }
    Ok(Some(want))
}

pub(super) fn apply_icon_override(
    site: &IconSite,
    replaced: &str,
    deadline: Instant,
    state_lock_id: Option<(u64, u64)>,
) -> Result<IconClaim, String> {
    let target = site.target_desktop();
    let icon = resolve_replaced_icon(site, replaced);
    let _data_lock = lock_data_dir_before(&site.data_dir(), deadline, state_lock_id)?;
    match load_target_regular(&target)? {
        LoadedRegular::Missing => {
            let Some(want) = route_a_want(site, &target, &icon)? else {
                return Ok(IconClaim::Skipped);
            };
            create_file_versioned(&target, &want)
                .map_err(|e| map_version_err(&target, "create", e))?;
            Ok(IconClaim::Applied(icon))
        }
        LoadedRegular::Foreign => Ok(IconClaim::Foreign(target)),
        LoadedRegular::Regular(text, version) if has_leading_mark(&text) => {
            let Some(want) = route_a_want(site, &target, &icon)? else {
                return Ok(IconClaim::Skipped);
            };
            if want == text {
                return Ok(IconClaim::Unchanged);
            }
            replace_file_versioned(&target, &version, &want, None)
                .map_err(|e| map_version_err(&target, "replace", e))?;
            Ok(IconClaim::Applied(icon))
        }
        LoadedRegular::Regular(text, version) => {
            let Some(expected) = manifest_desktop_digest(site) else {
                return Ok(IconClaim::Foreign(target));
            };
            let stripped = strip_route_b(&text);
            let base = match &stripped {
                Some((restored, _)) => restored.as_str(),
                None => text.as_str(),
            };
            if base.len() as u64 > DESKTOP_BASE_MAX || sha256_hex(base.as_bytes()) != expected {
                return Ok(IconClaim::Foreign(target));
            }
            let Some(want) =
                fmt_route_b(base, &icon).filter(|s| s.len() as u64 <= DESKTOP_MARKED_MAX)
            else {
                return Ok(IconClaim::Foreign(target));
            };
            if want == text {
                return Ok(IconClaim::Unchanged);
            }
            replace_file_versioned(&target, &version, &want, None)
                .map_err(|e| map_version_err(&target, "replace", e))?;
            Ok(IconClaim::Applied(icon))
        }
    }
}

pub(super) fn release_icon_override(
    site: &IconSite,
    deadline: Instant,
    state_lock_id: Option<(u64, u64)>,
) -> Result<IconRelease, String> {
    let target = site.target_desktop();
    let _data_lock = lock_data_dir_before(&site.data_dir(), deadline, state_lock_id)?;
    match load_target_regular(&target)? {
        LoadedRegular::Missing | LoadedRegular::Foreign => Ok(IconRelease::None),
        LoadedRegular::Regular(text, version) if has_leading_mark(&text) => {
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
            let Some((restored, _)) = strip_route_b(&text) else {
                return Ok(IconRelease::None);
            };
            replace_file_versioned(&target, &version, &restored, None)
                .map_err(|e| map_version_err(&target, "replace", e))?;
            Ok(IconRelease::Restored)
        }
    }
}

pub(super) fn format_claim_status(base: String, claim: IconClaim) -> String {
    match claim {
        IconClaim::Applied(icon) => format!("{base} (icon: {icon})"),
        IconClaim::Unchanged | IconClaim::Skipped => base,
        IconClaim::Foreign(path) => format!(
            "{base}; left {} alone, Flea did not write it",
            shown_path(&path)
        ),
    }
}

pub(super) fn format_release_status(base: String, release: IconRelease, no_record: bool) -> String {
    match (release, no_record) {
        (IconRelease::None, _) => base,
        (IconRelease::Removed, true) => "dock: removed desktop icon override".to_string(),
        (IconRelease::Restored, true) => "dock: restored desktop icon".to_string(),
        (IconRelease::Removed, false) => format!("{base}; removed desktop icon override"),
        (IconRelease::Restored, false) => format!("{base}; restored desktop icon"),
    }
}
