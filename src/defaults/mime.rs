// Coordinated two-MIME default claiming and release over xdg-mime and ~/.config/mimeapps.list.
use super::drop::{drop_default, prepend_default, user_handlers};
use super::{DESKTOP_ID, EXIT_XDG_MIME, MIME, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{config_home, create_file, data_home, read_text, replace_file};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// Trash scheme handler registered alongside inode/directory so trash:/// URIs open in Flea.
pub(super) const TRASH_MIME: &str = "x-scheme-handler/trash";
pub(super) const CLAIMED_MIMES: [&str; 2] = [MIME, TRASH_MIME];

pub(super) fn claim_mimes() -> Vec<Result<String, Refusal>> {
    let path = match mimeapps_path() {
        Ok(p) => p,
        Err(e) => return vec![Err(e.into())],
    };
    let mut was = Vec::with_capacity(CLAIMED_MIMES.len());
    for mime in CLAIMED_MIMES {
        match query_default_for(mime) {
            Ok(id) => was.push(id),
            Err(refusal) => return vec![Err(refusal)],
        }
    }
    if was.iter().all(|id| id == DESKTOP_ID) {
        return CLAIMED_MIMES
            .iter()
            .map(|mime| Ok(format!("{mime}: already {DESKTOP_ID}")))
            .collect();
    }
    let prior = match read_optional_mimeapps(&path) {
        Ok(text) => text,
        Err(refusal) => return vec![Err(refusal)],
    };
    let tails: [Vec<String>; 2] = std::array::from_fn(|i| {
        if was[i] == DESKTOP_ID {
            Vec::new()
        } else {
            prior
                .as_deref()
                .map(|text| user_handlers(text, CLAIMED_MIMES[i], DESKTOP_ID))
                .unwrap_or_default()
        }
    });
    match apply_claim(&path, &was, &tails) {
        Ok(lines) => lines.into_iter().map(Ok).collect(),
        Err(mut refusal) => {
            if let Err(rb_err) = rollback_mimeapps(&path, prior.as_deref()) {
                refusal
                    .text
                    .push_str(&format!("; rollback of {} failed: {}", path.display(), rb_err));
            }
            vec![Err(refusal)]
        }
    }
}

fn apply_claim(
    path: &Path,
    was: &[String],
    tails: &[Vec<String>; 2],
) -> Result<Vec<String>, Refusal> {
    for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
        if was[i] != DESKTOP_ID {
            xdg_mime(&["default", DESKTOP_ID, mime])?;
        }
    }
    if tails.iter().any(|tail| !tail.is_empty()) {
        let mut text = read_text(path, MIMEAPPS_MAX).map_err(|e| read_err(path, &e))?;
        for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
            if !tails[i].is_empty() {
                text = prepend_default(&text, mime, DESKTOP_ID, &tails[i]);
            }
        }
        replace_file(path, &text)?;
    }
    for mime in CLAIMED_MIMES {
        // xdg-mime exits 0 whatever it wrote, so every claimed key is read back after the final write.
        let now = query_default_for(mime)?;
        if now != DESKTOP_ID {
            return Err(claim_mismatch(mime, &now));
        }
    }
    Ok(CLAIMED_MIMES
        .iter()
        .enumerate()
        .map(|(i, mime)| {
            if was[i] == DESKTOP_ID {
                format!("{mime}: already {DESKTOP_ID}")
            } else {
                format!(
                    "{mime}: {DESKTOP_ID}, was {}; written to {} by xdg-mime",
                    handler_name(&was[i]),
                    path.display()
                )
            }
        })
        .collect())
}

fn claim_mismatch(mime: &str, now: &str) -> Refusal {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if let Some(shadow) = config_home()
        .ok()
        .and_then(|dir| shadowing_mimeapps_for(&dir, &desktops, mime, now))
    {
        return format!(
            "xdg-mime default exited 0 but {} still resolves to {}. {} defines it in [Default Applications] and takes precedence over mimeapps.list",
            mime,
            handler_name(now),
            shadow.display()
        )
        .into();
    }
    format!(
        "xdg-mime default exited 0 but {} still resolves to {}; the desktop skips an entry whose Exec is not on PATH, so check that flea is",
        mime,
        handler_name(now)
    )
    .into()
}

fn rollback_mimeapps(path: &Path, prior: Option<&str>) -> Result<(), String> {
    match prior {
        Some(old) => {
            if path.exists() {
                replace_file(path, old)
            } else {
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir)
                        .map_err(|e| format!("{} could not be created: {}", dir.display(), io_message(&e)))?;
                }
                create_file(path, old)
            }
        }
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_message(&e)),
        },
    }
}

pub(super) fn release_mimes() -> Vec<Result<String, Refusal>> {
    let path = match mimeapps_path() {
        Ok(p) => p,
        Err(e) => return vec![Err(e.into())],
    };
    let prior = match read_optional_mimeapps(&path) {
        Ok(text) => text,
        Err(refusal) => return vec![Err(refusal)],
    };
    let file_existed = prior.is_some();
    let mut removed = [false; 2];
    if let Some(mut text) = prior {
        for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
            if let Some(without) = drop_default(&text, mime, DESKTOP_ID) {
                text = without;
                removed[i] = true;
            }
        }
        if removed.iter().any(|&changed| changed)
            && let Err(e) = replace_file(&path, &text)
        {
            return vec![Err(e.into())];
        }
    }
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut out = Vec::with_capacity(CLAIMED_MIMES.len());
    for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
        let now = match query_default_for(mime) {
            Ok(id) => id,
            Err(refusal) => {
                out.push(Err(refusal));
                continue;
            }
        };
        if now == DESKTOP_ID {
            if let Some(shadow) = override_mimeapps_for(&desktops, mime, DESKTOP_ID) {
                out.push(Err(format!(
                    "{mime}: still resolves to {DESKTOP_ID}; {} defines it in [Default Applications] and takes precedence over mimeapps.list",
                    shadow.display()
                )
                .into()));
                continue;
            }
            if removed[i] {
                out.push(Err(format!(
                    "{mime}: removed {DESKTOP_ID} from {}, but {mime} still resolves to {DESKTOP_ID}",
                    path.display()
                )
                .into()));
                continue;
            }
        }
        if removed[i] {
            out.push(Ok(format!(
                "{mime}: now {}, Flea's line removed from {}",
                handler_name(&now),
                path.display()
            )));
        } else if file_existed {
            out.push(Ok(format!(
                "{mime}: nothing to undo, {} does not name {DESKTOP_ID}",
                path.display()
            )));
        } else {
            out.push(Ok(format!(
                "{mime}: nothing to undo, {} does not exist",
                path.display()
            )));
        }
    }
    out
}

fn read_err(path: &Path, e: &std::io::Error) -> String {
    format!("{} could not be read: {}", path.display(), io_message(e))
}

fn read_optional_mimeapps(path: &Path) -> Result<Option<String>, Refusal> {
    match read_text(path, MIMEAPPS_MAX) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(path, &e).into()),
    }
}

fn handler_name(id: &str) -> &str {
    if id.is_empty() {
        "nothing"
    } else {
        id
    }
}

fn query_default_for(mime: &str) -> Result<String, Refusal> {
    xdg_mime(&["query", "default", mime])
}

// xdg-mime keeps its own stderr, so its complaint reaches the user and nothing here restates it.
fn xdg_mime(args: &[&str]) -> Result<String, Refusal> {
    let mut command = if args.first() == Some(&"query") {
        crate::backend::locale::command("xdg-mime")
    } else {
        Command::new("xdg-mime")
    };
    let out = command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| missing_xdg_mime())?;
    if !out.status.success() {
        return Err(exited(args, out.status.code()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub(super) fn missing_xdg_mime() -> Refusal {
    Refusal {
        text: "xdg-mime is not installed. Install xdg-utils.".to_string(),
        status: EXIT_XDG_MIME,
    }
}

// A signal leaves no status, which reads as -1.
pub(super) fn exited(args: &[&str], code: Option<i32>) -> Refusal {
    Refusal {
        text: format!(
            "xdg-mime {} could not finish (exit status {})",
            args.join(" "),
            code.unwrap_or(-1)
        ),
        status: EXIT_XDG_MIME,
    }
}

fn mimeapps_path() -> Result<PathBuf, String> {
    Ok(config_home()?.join("mimeapps.list"))
}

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
fn override_mimeapps_for(desktops: &str, mime: &str, target: &str) -> Option<PathBuf> {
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
