// Per-MIME default claiming and release over xdg-mime and ~/.config/mimeapps.list.
use super::{DESKTOP_ID, EXIT_XDG_MIME, MIME, MIMEAPPS_MAX, Refusal, drop_default};
use crate::error::io_message;
use crate::userfile::{config_home, read_text, replace_file};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// Trash scheme handler registered alongside inode/directory so trash:/// URIs open in Flea.
pub(super) const TRASH_MIME: &str = "x-scheme-handler/trash";
pub(super) const CLAIMED_MIMES: [&str; 2] = [MIME, TRASH_MIME];

pub(super) fn claim_mime_for(mime: &str) -> Result<String, Refusal> {
    let was = query_default_for(mime)?;
    if was == DESKTOP_ID {
        return Ok(format!("{}: already {}", mime, DESKTOP_ID));
    }
    xdg_mime(&["default", DESKTOP_ID, mime])?;
    // xdg-mime exits 0 whatever it wrote, so the answer is read back rather than trusted.
    let now = query_default_for(mime)?;
    if now != DESKTOP_ID {
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        if let Some(path) = config_home()
            .ok()
            .and_then(|dir| shadowing_mimeapps_for(&dir, &desktops, mime, &now))
        {
            return Err(format!(
                "xdg-mime default exited 0 but {} still resolves to {}. {} defines it in [Default Applications] and takes precedence over mimeapps.list",
                mime,
                handler_name(&now),
                path.display()
            )
            .into());
        }
        return Err(format!(
            "xdg-mime default exited 0 but {} still resolves to {}; the desktop skips an entry whose Exec is not on PATH, so check that flea is",
            mime,
            handler_name(&now)
        )
        .into());
    }
    Ok(format!(
        "{}: {}, was {}; written to {} by xdg-mime",
        mime,
        DESKTOP_ID,
        handler_name(&was),
        mimeapps_path()?.display()
    ))
}

pub(super) fn release_mime_for(mime: &str) -> Result<String, Refusal> {
    let path = mimeapps_path()?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(format!(
                "{}: nothing to undo, {} does not exist",
                mime,
                path.display()
            ));
        }
        Err(e) => {
            return Err(
                format!("{} could not be read: {}", path.display(), io_message(&e)).into(),
            );
        }
    };
    let Some(without) = drop_default(&text, mime, DESKTOP_ID) else {
        return Ok(format!(
            "{}: nothing to undo, {} does not name {}",
            mime,
            path.display(),
            DESKTOP_ID
        ));
    };
    replace_file(&path, &without)?;
    let now = query_default_for(mime)?;
    Ok(format!(
        "{}: now {}, Flea's line removed from {}",
        mime,
        handler_name(&now),
        path.display()
    ))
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
    for desktop in desktops
        .split(':')
        .filter(|name| !name.is_empty() && !name.contains('/'))
    {
        let path = config.join(format!("{}-mimeapps.list", desktop.to_ascii_lowercase()));
        let Ok(text) = read_text(&path, MIMEAPPS_MAX) else {
            continue;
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
                if value.split(';').any(|id| id.trim() == now) {
                    return Some(path);
                }
                break;
            }
        }
    }
    None
}
