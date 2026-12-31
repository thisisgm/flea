// Override discovery for ~/.config/mimeapps.list and desktop/system mimeapps.list files.
use super::{DESKTOP_ID, MIMEAPPS_MAX};
#[cfg(test)]
use super::MIME;
use crate::userfile::{config_home, data_home, read_text};
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(super) fn shadowing_mimeapps(config: &Path, desktops: &str, now: &str) -> Option<PathBuf> {
    shadowing_mimeapps_for(config, desktops, MIME, now)
}

// Sample: hyprland-mimeapps.list has [Default Applications] with inode/directory=folio.desktop.
pub(super) fn shadowing_mimeapps_for(
    config: &Path,
    desktops: &str,
    mime: &str,
    now: &str,
) -> Option<PathBuf> {
    if now.is_empty() || now == DESKTOP_ID {
        return None;
    }
    desktop_mimeapps_for(config, desktops, mime, now)
}

// Finds the first `<desktop>-mimeapps.list` under `dir` whose [Default Applications] maps `mime` to `target`.
pub(super) fn desktop_mimeapps_for(
    dir: &Path,
    desktops: &str,
    mime: &str,
    target: &str,
) -> Option<PathBuf> {
    if target.is_empty() {
        return None;
    }
    for desktop in desktops
        .split(':')
        .filter(|name| !name.is_empty() && !name.contains('/'))
    {
        let path = dir.join(format!("{}-mimeapps.list", desktop.to_ascii_lowercase()));
        if file_defaults_name(&path, mime, target) {
            return Some(path);
        }
    }
    None
}

// Finds any mimeapps.list other than ~/.config/mimeapps.list that still maps `mime` to `target`.
pub(super) fn override_mimeapps_for(desktops: &str, mime: &str, target: &str) -> Option<PathBuf> {
    if let Ok(config) = config_home()
        && let Some(found) = desktop_mimeapps_for(&config, desktops, mime, target)
    {
        return Some(found);
    }
    let config_dirs = std::env::var_os("XDG_CONFIG_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let dirs = std::env::split_paths(&config_dirs)
        .chain(data_home().ok().map(|d| d.join("applications")))
        .chain(std::env::split_paths(&data_dirs).map(|d| d.join("applications")));
    for dir in dirs {
        if let Some(found) = desktop_mimeapps_for(&dir, desktops, mime, target) {
            return Some(found);
        }
        let plain = dir.join("mimeapps.list");
        if file_defaults_name(&plain, mime, target) {
            return Some(plain);
        }
    }
    None
}

fn file_defaults_name(path: &Path, mime: &str, target: &str) -> bool {
    let Ok(text) = read_text(path, MIMEAPPS_MAX) else {
        return false;
    };
    let mut in_defaults = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_defaults = trimmed == "[Default Applications]";
        } else if in_defaults {
            let Some(value) = trimmed
                .strip_prefix(mime)
                .and_then(|rest| rest.strip_prefix('='))
            else {
                continue;
            };
            return value.split(';').any(|id| id.trim() == target);
        }
    }
    false
}
