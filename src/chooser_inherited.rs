use crate::error::io_message;
use crate::userfile::data_home;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const DIRECTORY: &str = "xdg-desktop-portal";
const GENERATED: &str = "# flea copied portal settings: ";
const DESKTOP_SUFFIX: &str = "-portals.conf";

// Sample input: "ubuntu:GNOME" prefers ubuntu-portals.conf, then gnome-portals.conf, then portals.conf.
pub(super) fn desktop_files<'a>(
    dir: &'a Path,
    desktops: &'a str,
) -> impl Iterator<Item = PathBuf> + 'a {
    desktops
        .split(':')
        .filter(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .map(move |name| dir.join(format!("{}{DESKTOP_SUFFIX}", name.to_ascii_lowercase())))
}

// Select the user file the portal reads and the vendor routing available for an override.
pub(super) fn effective_conf(
    dir: &Path,
    command: &str,
    desktops: &str,
    resolve: impl FnOnce(&str) -> Option<PathBuf>,
) -> Result<(PathBuf, bool, Option<PathBuf>), String> {
    if let Some(desktop) = desktop_files(dir, desktops).find(|file| file.is_file()) {
        return Ok((desktop, true, None));
    }
    // With no desktop named, a desktop file here may be the one the portal reads.
    let found = user_desktop_files(dir)?;
    if desktops.is_empty() && !found.is_empty() {
        return Err(super::unknown_desktop(&found, command));
    }
    let plain = dir.join("portals.conf");
    let template = resolve(desktops);
    if template.is_some() && !plain.exists() {
        if let Some(desktop) = desktop_files(dir, desktops).next() {
            return Ok((desktop, true, template));
        }
    }
    Ok((plain, false, template))
}

pub(super) fn resolve(desktops: &str) -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    let data = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    resolve_in(
        desktops,
        &config,
        data_home().ok(),
        &data,
        Path::new("/etc"),
        Path::new("/usr/share"),
    )
}

// Sample input: XDG_CONFIG_DIRS="/site/xdg:/etc/xdg" searches those roots before data directories.
pub(super) fn resolve_in(
    desktops: &str,
    config: &OsStr,
    data_home: Option<PathBuf>,
    data: &OsStr,
    etc: &Path,
    share: &Path,
) -> Option<PathBuf> {
    let roots = std::env::split_paths(config)
        .chain([etc.to_path_buf()])
        .chain(data_home)
        .chain(std::env::split_paths(data))
        .chain([share.to_path_buf()]);
    find(desktops, roots)
}

// Undo reads the directory so it also finds a desktop-specific file when run over SSH.
// Sample input: a folder holding portals.conf and hyprland-portals.conf gives the latter.
pub(super) fn user_desktop_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "{} could not be read: {}",
                dir.display(),
                io_message(&error)
            ))
        }
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(DESKTOP_SUFFIX))
        })
        .collect();
    found.sort();
    Ok(found)
}

pub(super) fn find(desktops: &str, roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    roots
        .into_iter()
        .filter(|root| root.is_absolute())
        .find_map(|root| {
            let dir = root.join(DIRECTORY);
            let mut candidates = desktop_files(&dir, desktops).chain([dir.join("portals.conf")]);
            candidates.find(|file| file.is_file())
        })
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
