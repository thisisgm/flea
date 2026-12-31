// Coordinated two-MIME default claiming and release over xdg-mime and ~/.config/mimeapps.list.
use super::drop::{drop_default, prepend_default, user_handlers};
use super::shadow::{override_mimeapps_for, shadowing_mimeapps_for};
use super::{DESKTOP_ID, EXIT_XDG_MIME, MIME, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{config_home, create_file, read_text, replace_file};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// Trash scheme handler registered alongside inode/directory so trash:/// URIs open in Flea.
pub(super) const TRASH_MIME: &str = "x-scheme-handler/trash";
pub(super) const CLAIMED_MIMES: [&str; 2] = [MIME, TRASH_MIME];

enum PriorMimeapps {
    Absent { created: bool },
    Existing { content: String, mutated: bool },
}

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
    let mut prior = match read_optional_mimeapps(&path) {
        Ok(Some(content)) => PriorMimeapps::Existing {
            content,
            mutated: false,
        },
        Ok(None) => PriorMimeapps::Absent { created: false },
        Err(refusal) => return vec![Err(refusal)],
    };
    let tails: [Vec<String>; 2] = std::array::from_fn(|i| {
        if was[i] == DESKTOP_ID {
            Vec::new()
        } else {
            match &prior {
                PriorMimeapps::Existing { content, .. } => {
                    user_handlers(content, CLAIMED_MIMES[i], DESKTOP_ID)
                }
                PriorMimeapps::Absent { .. } => Vec::new(),
            }
        }
    });
    match apply_claim(&path, &was, &tails, &mut prior) {
        Ok(lines) => lines.into_iter().map(Ok).collect(),
        Err(mut refusal) => {
            if let Err(rb_err) = rollback_mimeapps(&path, &prior) {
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
    prior: &mut PriorMimeapps,
) -> Result<Vec<String>, Refusal> {
    for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
        if was[i] != DESKTOP_ID {
            let absent_before = matches!(prior, PriorMimeapps::Absent { created: false })
                && fs::symlink_metadata(path).is_err_and(|e| e.kind() == ErrorKind::NotFound);
            if let PriorMimeapps::Existing { mutated, .. } = prior {
                *mutated = true;
            }
            let res = xdg_mime(&["default", DESKTOP_ID, mime]);
            if absent_before
                && fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
            {
                *prior = PriorMimeapps::Absent { created: true };
            }
            res?;
        }
    }
    // Always validate the written file against MIMEAPPS_MAX so every accepted claim stays undoable.
    let post = read_optional_mimeapps(path)?;
    if tails.iter().any(|tail| !tail.is_empty()) {
        let mut text = post.ok_or_else(|| {
            Refusal::from(format!(
                "{} was not found after xdg-mime default",
                path.display()
            ))
        })?;
        for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
            if !tails[i].is_empty() {
                text = prepend_default(&text, mime, DESKTOP_ID, &tails[i]);
            }
        }
        if text.len() as u64 > MIMEAPPS_MAX {
            return Err(format!(
                "{} would exceed {} bytes after claiming defaults",
                path.display(),
                MIMEAPPS_MAX
            )
            .into());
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

fn rollback_mimeapps(path: &Path, prior: &PriorMimeapps) -> Result<(), String> {
    match prior {
        PriorMimeapps::Existing {
            content,
            mutated: true,
        } => {
            if read_text(path, MIMEAPPS_MAX).ok().as_deref() == Some(content.as_str()) {
                return Ok(());
            }
            if path.exists() {
                replace_file(path, content)
            } else {
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir).map_err(|e| {
                        format!("{} could not be created: {}", dir.display(), io_message(&e))
                    })?;
                }
                create_file(path, content)
            }
        }
        PriorMimeapps::Existing { mutated: false, .. }
        | PriorMimeapps::Absent { created: false } => Ok(()),
        PriorMimeapps::Absent { created: true } => match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_file() => match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
                Err(e) => Err(io_message(&e)),
            },
            Ok(_) => Err("path is no longer a regular file".to_string()),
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
            let text = if let Some(shadow) = override_mimeapps_for(&desktops, mime, DESKTOP_ID) {
                format!(
                    "{mime}: still resolves to {DESKTOP_ID}; {} defines it in [Default Applications] and takes precedence over mimeapps.list",
                    shadow.display()
                )
            } else if removed[i] {
                format!(
                    "{mime}: removed {DESKTOP_ID} from {}, but {mime} still resolves to {DESKTOP_ID} from another configuration file",
                    path.display()
                )
            } else {
                format!(
                    "{mime}: still resolves to {DESKTOP_ID} from another configuration file outside {}",
                    path.display()
                )
            };
            out.push(Err(text.into()));
            continue;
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
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(path, &e).into()),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                match fs::metadata(path) {
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        return Err(format!(
                            "{} is a dangling symlink; fix or remove it before changing defaults",
                            path.display()
                        )
                        .into());
                    }
                    Err(e) => return Err(read_err(path, &e).into()),
                    Ok(_) => {}
                }
            }
            read_text(path, MIMEAPPS_MAX)
                .map(Some)
                .map_err(|e| read_err(path, &e).into())
        }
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
