use crate::error::io_message;
use crate::userfile::data_home;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const DIRECTORY: &str = "xdg-desktop-portal";
const GENERATED: &str = "# flea copied portal settings: ";
const DESKTOP_SUFFIX: &str = "-portals.conf";

fn expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|dl| Instant::now() >= dl)
}

fn lookup_timeout() -> String {
    "portal configuration lookup timed out; nothing was changed".to_string()
}

fn valid_desktop_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn desktop_filenames_before(
    desktops: &str,
    deadline: Option<Instant>,
) -> Result<Vec<String>, String> {
    if expired(deadline) {
        return Err(lookup_timeout());
    }
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for name in desktops.split(':') {
        if expired(deadline) {
            return Err(lookup_timeout());
        }
        if !valid_desktop_token(name) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if seen.insert(lower.clone()) {
            names.push(format!("{lower}{DESKTOP_SUFFIX}"));
        }
    }
    Ok(names)
}

// Sample input: "ubuntu:GNOME" prefers ubuntu-portals.conf, then gnome-portals.conf, then portals.conf.
pub(super) fn desktop_files<'a>(
    dir: &'a Path,
    desktops: &'a str,
) -> impl Iterator<Item = PathBuf> + 'a {
    let mut seen = HashSet::new();
    desktops
        .split(':')
        .filter(|name| valid_desktop_token(name))
        .filter_map(move |name| {
            let lower = name.to_ascii_lowercase();
            if seen.contains(&lower) {
                None
            } else {
                seen.insert(lower.clone());
                Some(dir.join(format!("{lower}{DESKTOP_SUFFIX}")))
            }
        })
}

// Select the user file the portal reads and the vendor routing available for an override.
pub(super) fn effective_conf(
    dir: &Path,
    command: &str,
    desktops: &str,
    deadline: Option<Instant>,
    resolve: impl FnOnce(&str, Option<Instant>) -> Result<Option<PathBuf>, String>,
) -> Result<(PathBuf, bool, Option<PathBuf>), String> {
    for file in desktop_files(dir, desktops) {
        if expired(deadline) {
            return Err(lookup_timeout());
        }
        if file.is_file() {
            return Ok((file, true, None));
        }
    }
    if expired(deadline) {
        return Err(lookup_timeout());
    }
    // With no desktop named, a desktop file here may be the one the portal reads.
    let found = user_desktop_files_before(dir, deadline)?;
    if desktops.is_empty() && !found.is_empty() {
        return Err(super::unknown_desktop(&found, command));
    }
    let plain = dir.join("portals.conf");
    let template = resolve(desktops, deadline)?;
    if expired(deadline) {
        return Err(lookup_timeout());
    }
    if template.is_some()
        && !plain.exists()
        && let Some(desktop) = desktop_files(dir, desktops).next()
    {
        return Ok((desktop, true, template));
    }
    Ok((plain, false, template))
}

pub(super) fn resolve_before(
    desktops: &str,
    deadline: Option<Instant>,
) -> Result<Option<PathBuf>, String> {
    let config = std::env::var_os("XDG_CONFIG_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    let data = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    resolve_in_before(
        desktops,
        &config,
        data_home().ok(),
        &data,
        Path::new("/etc"),
        Path::new("/usr/share"),
        deadline,
    )
}

#[cfg(test)]
pub(super) fn resolve_in(
    desktops: &str,
    config: &OsStr,
    data_home: Option<PathBuf>,
    data: &OsStr,
    etc: &Path,
    share: &Path,
) -> Option<PathBuf> {
    resolve_in_before(desktops, config, data_home, data, etc, share, None).unwrap()
}

// Sample input: XDG_CONFIG_DIRS="/site/xdg:/etc/xdg" searches those roots before data directories.
pub(super) fn resolve_in_before(
    desktops: &str,
    config: &OsStr,
    data_home: Option<PathBuf>,
    data: &OsStr,
    etc: &Path,
    share: &Path,
    deadline: Option<Instant>,
) -> Result<Option<PathBuf>, String> {
    let roots = std::env::split_paths(config)
        .chain([etc.to_path_buf()])
        .chain(data_home)
        .chain(std::env::split_paths(data))
        .chain([share.to_path_buf()]);
    find_before(desktops, roots, deadline)
}

// Undo reads the directory so it also finds a desktop-specific file when run over SSH.
// Sample input: a folder holding portals.conf and hyprland-portals.conf gives the latter.
pub(super) fn user_desktop_files_before(
    dir: &Path,
    deadline: Option<Instant>,
) -> Result<Vec<PathBuf>, String> {
    if expired(deadline) {
        return Err(lookup_timeout());
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "{} could not be read: {}",
                crate::claims::shown_path(dir),
                io_message(&error)
            ))
        }
    };
    let mut found = Vec::new();
    for entry in entries {
        if expired(deadline) {
            return Err(lookup_timeout());
        }
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(DESKTOP_SUFFIX))
        {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
pub(super) fn find(desktops: &str, roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    find_before(desktops, roots, None).unwrap()
}

pub(super) fn find_before(
    desktops: &str,
    roots: impl IntoIterator<Item = PathBuf>,
    deadline: Option<Instant>,
) -> Result<Option<PathBuf>, String> {
    let filenames = desktop_filenames_before(desktops, deadline)?;
    let mut seen_roots: HashSet<OsString> = HashSet::new();
    for root in roots {
        if expired(deadline) {
            return Err(lookup_timeout());
        }
        if !root.is_absolute() || !seen_roots.insert(root.as_os_str().to_os_string()) {
            continue;
        }
        let dir = root.join(DIRECTORY);
        for name in filenames.iter().map(String::as_str).chain(["portals.conf"]) {
            if expired(deadline) {
                return Err(lookup_timeout());
            }
            let file = dir.join(name);
            if file.is_file() {
                return Ok(Some(file));
            }
        }
    }
    Ok(None)
}

pub(super) fn mark(claimed: &str, restored: &str) -> String {
    format!(
        "{GENERATED}{:x}\n{claimed}",
        Sha256::digest(restored.as_bytes())
    )
}

// Sample input: "# flea copied portal settings: <SHA-256>\n[preferred]\ndefault=kde\n".
pub(super) fn is_unmodified_copy(text: &str) -> bool {
    text.strip_prefix(GENERATED)
        .and_then(|rest| rest.split_once('\n'))
        .is_some_and(|(expected, body)| {
            expected == format!("{:x}", Sha256::digest(body.as_bytes()))
        })
}
