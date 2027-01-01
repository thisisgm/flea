// Override discovery and pre-spawn input validation for mimeapps.list, defaults.list, and mimeinfo.cache.
use super::{DESKTOP_ID, MIMEAPPS_MAX};
#[cfg(test)]
use super::MIME;
use crate::claims::{bound_path, shown_path, PATH_DISPLAY_MAX};
use crate::userfile::{data_home, read_text};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum OverrideState { Named(PathBuf), Unreadable(PathBuf), TimedOut, None }

fn expired(deadline: Option<Instant>) -> bool { deadline.is_some_and(|dl| Instant::now() >= dl) }

fn validation_timeout(path: &Path) -> String {
    format!(
        "timed out validating external MIME resolver files outside {}; left untouched",
        shown_path(path)
    )
}

#[derive(Debug, PartialEq, Eq)]
enum FileCheck { Absent, Clean, Named, Unreadable }

enum MenuPrefix { None, Safe(OsString), Unsafe(OsString) }

struct ResolverPaths {
    user_meta: Option<(u64, u64)>,
    user_parent_canon: Option<PathBuf>,
    desktops: Vec<String>,
    config_dirs: Vec<PathBuf>,
    app_dirs: Vec<PathBuf>,
    menu_prefix: MenuPrefix,
}

impl ResolverPaths {
    fn discover(user_mimeapps: &Path, desktops: &str, deadline: Option<Instant>) -> Result<Self, ()> {
        if expired(deadline) { return Err(()); }
        let user_meta = fs::metadata(user_mimeapps).ok().map(|m| (m.dev(), m.ino()));
        let user_parent_canon = user_mimeapps.parent().and_then(|p| fs::canonicalize(p).ok());
        let desktops = desktop_tokens(desktops).collect();
        let raw_cfg = std::env::var_os("XDG_CONFIG_DIRS")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/etc/xdg".into());
        let config_dirs = dedup_paths(std::env::split_paths(&raw_cfg), deadline)?;
        let raw_data = std::env::var_os("XDG_DATA_DIRS")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let app_dirs = dedup_paths(
            data_home().ok().map(|d| d.join("applications")).into_iter().chain(
                std::env::split_paths(&raw_data)
                    .filter(|d| !d.as_os_str().is_empty())
                    .map(|d| d.join("applications")),
            ),
            deadline,
        )?;
        let menu_prefix = classify_menu_prefix(std::env::var_os("XDG_MENU_PREFIX"));
        Ok(Self { user_meta, user_parent_canon, desktops, config_dirs, app_dirs, menu_prefix })
    }

    fn is_same_as_user_mimeapps(&self, candidate: &Path, user_mimeapps: &Path) -> bool {
        if candidate == user_mimeapps { return true; }
        if let Some(uid) = self.user_meta
            && fs::metadata(candidate).is_ok_and(|m| (m.dev(), m.ino()) == uid)
        {
            return true;
        }
        matches!(
            (self.user_parent_canon.as_deref(), candidate.parent(), user_mimeapps.file_name(), candidate.file_name()),
            (Some(u_dir), Some(c_parent), Some(u_name), Some(c_name))
                if u_name == c_name && fs::canonicalize(c_parent).ok().as_deref() == Some(u_dir)
        )
    }

    fn find_mimeapps<T>(
        &self,
        user_mimeapps: &Path,
        deadline: Option<Instant>,
        mut visit: impl FnMut(PathBuf) -> Option<T>,
    ) -> Result<Option<T>, ()> {
        if let Some(config) = user_mimeapps.parent() {
            for d in &self.desktops {
                if expired(deadline) { return Err(()); }
                if let Some(hit) = visit(config.join(format!("{d}-mimeapps.list"))) { return Ok(Some(hit)); }
            }
        }
        for dir in self.config_dirs.iter().chain(&self.app_dirs) {
            for d in &self.desktops {
                if expired(deadline) { return Err(()); }
                if let Some(hit) = visit(dir.join(format!("{d}-mimeapps.list"))) { return Ok(Some(hit)); }
            }
            if expired(deadline) { return Err(()); }
            if let Some(hit) = visit(dir.join("mimeapps.list")) { return Ok(Some(hit)); }
        }
        Ok(None)
    }
}

#[cfg(test)]
pub(super) fn shadowing_mimeapps(config: &Path, desktops: &str, now: &str) -> Option<PathBuf> {
    shadowing_mimeapps_for_before(config, desktops, MIME, now, None)
}

#[cfg(test)]
pub(super) fn shadowing_mimeapps_for(config: &Path, desktops: &str, mime: &str, now: &str) -> Option<PathBuf> {
    shadowing_mimeapps_for_before(config, desktops, mime, now, None)
}

// Sample: hyprland-mimeapps.list has [Default Applications] with inode/directory=folio.desktop.
pub(super) fn shadowing_mimeapps_for_before(
    config: &Path, desktops: &str, mime: &str, now: &str, deadline: Option<Instant>,
) -> Option<PathBuf> {
    if now.is_empty() || now == DESKTOP_ID { return None; }
    desktop_mimeapps_for_before(config, desktops, mime, now, deadline)
}

#[cfg(test)]
pub(super) fn desktop_mimeapps_for(dir: &Path, desktops: &str, mime: &str, target: &str) -> Option<PathBuf> {
    desktop_mimeapps_for_before(dir, desktops, mime, target, None)
}

// Finds the first `<desktop>-mimeapps.list` under `dir` whose [Default Applications] maps `mime` to `target`.
pub(super) fn desktop_mimeapps_for_before(
    dir: &Path, desktops: &str, mime: &str, target: &str, deadline: Option<Instant>,
) -> Option<PathBuf> {
    if target.is_empty() { return None; }
    for d in desktop_tokens(desktops) {
        if deadline.is_some_and(|dl| Instant::now() >= dl) { return None; }
        let path = dir.join(format!("{d}-mimeapps.list"));
        if file_defaults_name(&path, mime, target) { return Some(path); }
    }
    None
}

// Rejects unsafe XDG_MENU_PREFIX values and any non-regular file (FIFO, socket, device, directory)
// or dangling symlink among the resolver inputs xdg-mime will open, before writing or spawning.
pub(super) fn validate_resolver_inputs_before(
    user_mimeapps: &Path,
    desktops: &str,
    deadline: Option<Instant>,
) -> Result<(), String> {
    let paths = ResolverPaths::discover(user_mimeapps, desktops, deadline)
        .map_err(|()| validation_timeout(user_mimeapps))?;
    if let MenuPrefix::Unsafe(prefix) = &paths.menu_prefix {
        return Err(format!(
            "XDG_MENU_PREFIX '{}' escapes the applications directory and could not be verified",
            bound_path(Path::new(prefix), PATH_DISPLAY_MAX)
        ));
    }
    let check = |candidate: PathBuf| -> Option<String> {
        if paths.is_same_as_user_mimeapps(&candidate, user_mimeapps) || is_regular_or_absent(&candidate) {
            None
        } else {
            Some(format!("{} is not a regular file or is a dangling symlink and could not be verified", shown_path(&candidate)))
        }
    };
    if let Some(err) = paths.find_mimeapps(user_mimeapps, deadline, check).map_err(|()| validation_timeout(user_mimeapps))? {
        return Err(err);
    }
    let safe_prefix = match &paths.menu_prefix {
        MenuPrefix::Safe(p) => Some(p.as_os_str()),
        MenuPrefix::None | MenuPrefix::Unsafe(_) => None,
    };
    for app_dir in &paths.app_dirs {
        for candidate in safe_prefix
            .into_iter()
            .flat_map(|p| [concat_app_path(app_dir, p, "defaults.list"), concat_app_path(app_dir, p, "mimeinfo.cache")])
            .chain([app_dir.join("defaults.list"), app_dir.join("mimeinfo.cache")])
        {
            if expired(deadline) { return Err(validation_timeout(user_mimeapps)); }
            if let Some(err) = check(candidate) { return Err(err); }
        }
    }
    if expired(deadline) { return Err(validation_timeout(user_mimeapps)); }
    Ok(())
}

// Scans every explicit default config file outside `user_mimeapps` that xdg-mime consults before
// `.desktop` fallback, failing closed if any existing override file cannot be verified cleanly.
pub(super) fn check_external_override_before(
    user_mimeapps: &Path,
    desktops: &str,
    mime: &str,
    target: &str,
    deadline: Option<Instant>,
) -> OverrideState {
    if target.is_empty() { return OverrideState::None; }
    let Ok(paths) = ResolverPaths::discover(user_mimeapps, desktops, deadline) else {
        return OverrideState::TimedOut;
    };
    let mut first_unreadable: Option<PathBuf> = None;
    let inspect = |candidate: PathBuf, is_defaults: bool, unreadable: &mut Option<PathBuf>| -> Option<OverrideState> {
        if paths.is_same_as_user_mimeapps(&candidate, user_mimeapps) { return None; }
        match inspect_override_file(&candidate, is_defaults, mime, target) {
            FileCheck::Named => Some(OverrideState::Named(candidate)),
            FileCheck::Unreadable => { unreadable.get_or_insert(candidate); None }
            FileCheck::Absent | FileCheck::Clean => None,
        }
    };
    match paths.find_mimeapps(user_mimeapps, deadline, |p| inspect(p, false, &mut first_unreadable)) {
        Ok(Some(state)) => return state,
        Ok(None) => {}
        Err(()) => return OverrideState::TimedOut,
    }
    if let MenuPrefix::Unsafe(prefix) = &paths.menu_prefix {
        first_unreadable.get_or_insert_with(|| match paths.app_dirs.first() {
            Some(app_dir) => concat_app_path(app_dir, prefix, "defaults.list"),
            None => PathBuf::from(prefix),
        });
    }
    for app_dir in &paths.app_dirs {
        if let MenuPrefix::Safe(prefix) = &paths.menu_prefix {
            if expired(deadline) { return OverrideState::TimedOut; }
            if let Some(state) = inspect(concat_app_path(app_dir, prefix, "defaults.list"), true, &mut first_unreadable) {
                return state;
            }
        }
        if expired(deadline) { return OverrideState::TimedOut; }
        if let Some(state) = inspect(app_dir.join("defaults.list"), true, &mut first_unreadable) {
            return state;
        }
    }
    if expired(deadline) { return OverrideState::TimedOut; }
    first_unreadable.map_or(OverrideState::None, OverrideState::Unreadable)
}

fn desktop_tokens(desktops: &str) -> impl Iterator<Item = String> + '_ {
    let mut seen = HashSet::new();
    desktops
        .split(':')
        .filter(|name| !name.is_empty() && !name.contains('/'))
        .filter_map(move |name| {
            let lower = name.to_ascii_lowercase();
            if seen.contains(&lower) { None } else { seen.insert(lower.clone()); Some(lower) }
        })
}

fn dedup_paths(
    iter: impl IntoIterator<Item = PathBuf>,
    deadline: Option<Instant>,
) -> Result<Vec<PathBuf>, ()> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in iter {
        if expired(deadline) { return Err(()); }
        if dir.as_os_str().is_empty() { continue; }
        let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen.insert(key) { out.push(dir); }
    }
    Ok(out)
}

fn classify_menu_prefix(raw: Option<OsString>) -> MenuPrefix {
    let Some(prefix) = raw.filter(|v| !v.is_empty()) else {
        return MenuPrefix::None;
    };
    let is_unsafe = prefix.as_encoded_bytes().starts_with(b"/")
        || Path::new(&prefix).components().any(|c| {
            matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))
        });
    if is_unsafe { MenuPrefix::Unsafe(prefix) } else { MenuPrefix::Safe(prefix) }
}

fn concat_app_path(app_dir: &Path, prefix: &OsStr, suffix: &str) -> PathBuf {
    let mut raw = OsString::from(app_dir.as_os_str());
    raw.push("/");
    raw.push(prefix);
    raw.push(suffix);
    PathBuf::from(raw)
}

fn is_regular_or_absent(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => true,
        Err(_) => false,
        Ok(lmeta) if lmeta.file_type().is_symlink() => fs::metadata(path).is_ok_and(|m| m.is_file()),
        Ok(lmeta) => lmeta.file_type().is_file(),
    }
}

fn inspect_override_file(path: &Path, is_defaults_list: bool, mime: &str, target: &str) -> FileCheck {
    match fs::symlink_metadata(path) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return FileCheck::Absent;
        }
        Err(_) => return FileCheck::Unreadable,
        Ok(_) => {}
    }
    let Ok(text) = read_text(path, MIMEAPPS_MAX) else {
        return FileCheck::Unreadable;
    };
    if is_defaults_list {
        defaults_list_check(&text, mime, target)
    } else if mimeapps_override_names(&text, mime, target) {
        FileCheck::Named
    } else {
        FileCheck::Clean
    }
}

fn value_names_target(value: &str, target: &str) -> bool {
    value.split(';').any(|item| {
        let trimmed = item.trim();
        trimmed == target
            || trimmed.strip_prefix(target).is_some_and(|rest| rest.starts_with('\\'))
    })
}

fn mimeapps_override_names(text: &str, mime: &str, target: &str) -> bool {
    let mut in_defaults = false;
    for line in text.split('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_defaults =
                trimmed.starts_with("[Default Applications]") || (!line.starts_with('[') && in_defaults);
        } else if in_defaults
            && !trimmed.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == mime
            && value_names_target(value, target)
        {
            return true;
        }
    }
    false
}

fn defaults_list_check(text: &str, mime: &str, target: &str) -> FileCheck {
    let needle = format!("{mime}=");
    let mut ambiguous = false;
    for line in text.split('\n') {
        let has_needle = line.contains(&needle);
        let padded = !has_needle && line.split_once('=').is_some_and(|(k, _)| k.trim() == mime);
        if !has_needle && !padded {
            continue;
        }
        let slices = [
            line.split('=').nth(1),
            line.split_once(&needle).map(|(_, rest)| rest.split('=').next().unwrap_or(rest)),
        ];
        for slice in slices.into_iter().flatten() {
            if value_names_target(slice, target) {
                return FileCheck::Named;
            }
            if slice.split(';').next().is_some_and(|tok| tok.contains('\\')) {
                ambiguous = true;
            }
        }
    }
    if ambiguous { FileCheck::Unreadable } else { FileCheck::Clean }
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
        } else if in_defaults
            && let Some(value) = trimmed.strip_prefix(mime).and_then(|rest| rest.strip_prefix('='))
        {
            return value.split(';').any(|id| id.trim() == target);
        }
    }
    false
}

#[cfg(test)]
#[path = "shadow_tests.rs"]
mod tests;
