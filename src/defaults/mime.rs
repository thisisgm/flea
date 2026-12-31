// Coordinated two-MIME default claiming and release over xdg-mime and ~/.config/mimeapps.list.
use super::drop::{drop_default, mime_entry_count, prepend_default, user_handlers};
use super::rollback::{
    ClaimStage, PriorMimeapps, post_setter_has_expected, rollback_mimeapps, snapshot_mimeapps,
    target_matches_prior, versioned_op,
};
use super::shadow::{override_mimeapps_for, shadowing_mimeapps_for};
use super::{DESKTOP_ID, EXIT_XDG_MIME, MIME, MIMEAPPS_MAX, Refusal};
use crate::userfile::{
    VersionError, config_home, replace_file_versioned, restore_file_mode_versioned,
};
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
    // Validate mimeapps.list (dangling symlink, 1 MiB bound, non-regular file) even when already Flea.
    let prior = match snapshot_mimeapps(&path) {
        Ok(prior) => prior,
        Err(refusal) => return vec![Err(refusal)],
    };
    if was.iter().all(|id| id == DESKTOP_ID) {
        return CLAIMED_MIMES
            .iter()
            .map(|mime| Ok(format!("{mime}: already {DESKTOP_ID}")))
            .collect();
    }
    if let PriorMimeapps::Present { content, .. } = &prior {
        let duplicated: Vec<&str> = CLAIMED_MIMES
            .iter()
            .copied()
            .filter(|&mime| mime_entry_count(content, mime) > 1)
            .collect();
        if !duplicated.is_empty() {
            return vec![Err(format!(
                "{} lists {} more than once in [Default Applications]; combine duplicate entries into one line before running flea --default",
                path.display(),
                duplicated.join(", ")
            )
            .into())];
        }
    }
    let tails: [Vec<String>; 2] = std::array::from_fn(|i| {
        if was[i] == DESKTOP_ID {
            Vec::new()
        } else {
            match &prior {
                PriorMimeapps::Present { content, .. } => {
                    user_handlers(content, CLAIMED_MIMES[i], DESKTOP_ID)
                }
                PriorMimeapps::Absent => Vec::new(),
            }
        }
    });
    let mut stage = ClaimStage::Untouched;
    match apply_claim(&path, &was, &tails, &prior, &mut stage) {
        Ok(lines) => lines.into_iter().map(Ok).collect(),
        Err(mut refusal) => {
            if let Err(rb_err) = rollback_mimeapps(&path, &prior, &stage) {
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
    prior: &PriorMimeapps,
    stage: &mut ClaimStage,
) -> Result<Vec<String>, Refusal> {
    let mut succeeded = Vec::with_capacity(CLAIMED_MIMES.len());
    for (i, &mime) in CLAIMED_MIMES.iter().enumerate() {
        if was[i] != DESKTOP_ID {
            *stage = ClaimStage::Setters {
                succeeded: succeeded.clone(),
                failed: Some(mime),
            };
            xdg_mime(&["default", DESKTOP_ID, mime])?;
            succeeded.push(mime);
            *stage = ClaimStage::Setters {
                succeeded: succeeded.clone(),
                failed: None,
            };
        }
    }
    // Validate the post-setter file (type, symlink target, size <= 1 MiB, and expected entries)
    // before rewriting explicit tails or restoring file mode.
    let (post_content, post_version) = match snapshot_mimeapps(path) {
        Ok(PriorMimeapps::Present {
            content, version, ..
        }) => (content, version),
        Ok(PriorMimeapps::Absent) => {
            *stage = ClaimStage::Untouched;
            return Err(format!(
                "{} was removed or replaced concurrently after xdg-mime default; left untouched",
                path.display()
            )
            .into());
        }
        Err(refusal) => {
            if !refusal.text.contains("larger than") {
                *stage = ClaimStage::Untouched;
            }
            return Err(refusal);
        }
    };
    if !target_matches_prior(prior, &post_version) {
        *stage = ClaimStage::Untouched;
        return Err(format!(
            "{} target changed concurrently after xdg-mime default; left untouched",
            path.display()
        )
        .into());
    }
    let missing: Vec<&str> = succeeded
        .iter()
        .copied()
        .filter(|&mime| {
            let idx = usize::from(mime == TRASH_MIME);
            !post_setter_has_expected(&post_content, mime, &tails[idx])
        })
        .collect();
    if !missing.is_empty() {
        *stage = ClaimStage::Untouched;
        return Err(format!(
            "{} was replaced or modified concurrently after xdg-mime default (missing expected default for {}); left untouched",
            path.display(),
            missing.join(", ")
        )
        .into());
    }
    let prior_mode = match prior {
        PriorMimeapps::Present { mode, .. } => Some(*mode),
        PriorMimeapps::Absent => None,
    };
    let final_content = if tails.iter().any(|tail| !tail.is_empty()) {
        let mut text = post_content;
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
        versioned_op(
            stage,
            replace_file_versioned(path, &post_version, &text, prior_mode),
        )?;
        text
    } else {
        if let Some(mode) = prior_mode {
            versioned_op(
                stage,
                restore_file_mode_versioned(path, &post_version, mode),
            )?;
        }
        post_content
    };
    let expected_keys = succeeded
        .iter()
        .map(|&mime| {
            let idx = usize::from(mime == TRASH_MIME);
            let mut exp = Vec::with_capacity(1 + tails[idx].len());
            exp.push(DESKTOP_ID.to_string());
            exp.extend(tails[idx].iter().cloned());
            (mime, exp)
        })
        .collect();
    *stage = ClaimStage::Published {
        expected_content: final_content,
        expected_keys,
    };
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

pub(super) fn release_mimes() -> Vec<Result<String, Refusal>> {
    let path = match mimeapps_path() {
        Ok(p) => p,
        Err(e) => return vec![Err(e.into())],
    };
    let prior = match snapshot_mimeapps(&path) {
        Ok(prior) => prior,
        Err(refusal) => return vec![Err(refusal)],
    };
    let file_existed = matches!(prior, PriorMimeapps::Present { .. });
    let mut removed = [false; 2];
    if let PriorMimeapps::Present {
        mut content,
        mode,
        version,
    } = prior
    {
        for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
            if let Some(without) = drop_default(&content, mime, DESKTOP_ID) {
                content = without;
                removed[i] = true;
            }
        }
        if removed.iter().any(|&changed| changed)
            && let Err(e) = replace_file_versioned(&path, &version, &content, Some(mode))
                .map_err(VersionError::into_message)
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
