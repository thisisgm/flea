// Coordinated two-MIME default claiming and release over xdg-mime and ~/.config/mimeapps.list.
use super::drop::{drop_default, raw_claims_flea, user_handlers};
use super::rollback::{
    PriorMimeapps, prior_matches_live, published_matches_live, rollback_published,
    snapshot_mimeapps,
};
use super::shadow::{override_mimeapps_for, shadowing_mimeapps_for};
use super::stage::{publish_claim, stage_claim, validate_prior_keys};
use super::{DESKTOP_ID, EXIT_XDG_MIME, MIME, Refusal};
use crate::userfile::{VersionError, config_home, replace_file_versioned};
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
    // Snapshot and validate mimeapps.list before either initial query so oversized, dangling, or
    // malformed files refuse upfront and any swap during initial queries is detected.
    let prior = match snapshot_mimeapps(&path) {
        Ok(prior) => prior,
        Err(refusal) => return vec![Err(refusal)],
    };
    if let PriorMimeapps::Present { content, .. } = &prior
        && let Err(refusal) = validate_prior_keys(&path, content)
    {
        return vec![Err(refusal)];
    }
    let mut was = Vec::with_capacity(CLAIMED_MIMES.len());
    for mime in CLAIMED_MIMES {
        match query_default_for(mime) {
            Ok(id) => was.push(id),
            Err(refusal) => return vec![Err(refusal)],
        }
    }
    if was.iter().all(|id| id == DESKTOP_ID) {
        if !prior_matches_live(&path, &prior) {
            return vec![Err(format!(
                "{} was replaced or modified concurrently; left untouched",
                path.display()
            )
            .into())];
        }
        return CLAIMED_MIMES
            .iter()
            .map(|mime| Ok(format!("{mime}: already {DESKTOP_ID}")))
            .collect();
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
    let (final_text, claimed_now) = match stage_claim(&path, &was, &tails, &prior) {
        Ok(prepared) => prepared,
        Err(refusal) => return vec![Err(refusal)],
    };
    let published = match publish_claim(&path, &prior, final_text, &claimed_now, &tails) {
        Ok(published) => published,
        Err(refusal) => return vec![Err(refusal)],
    };
    match verify_claimed(&path, &was) {
        Ok(lines) => {
            let live_intact = match &published {
                Some(pub_rec) => published_matches_live(&path, pub_rec),
                None => prior_matches_live(&path, &prior),
            };
            if !live_intact {
                return vec![Err(format!(
                    "{} was replaced or modified concurrently; left untouched",
                    path.display()
                )
                .into())];
            }
            lines.into_iter().map(Ok).collect()
        }
        Err(mut refusal) => {
            if let Some(published) = &published
                && let Err(rb_err) = rollback_published(&path, &prior, published)
            {
                refusal
                    .text
                    .push_str(&format!("; rollback of {} failed: {}", path.display(), rb_err));
            }
            vec![Err(refusal)]
        }
    }
}

fn verify_claimed(path: &Path, was: &[String]) -> Result<Vec<String>, Refusal> {
    for mime in CLAIMED_MIMES {
        // xdg-mime exits 0 whatever it wrote, so every claimed key is read back after publish.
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
                    "{mime}: {DESKTOP_ID}, was {}; staged via xdg-mime and written to {}",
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
        content,
        mode,
        version,
    } = prior
    {
        let mut updated: Option<String> = None;
        for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
            let current = updated.as_deref().unwrap_or(&content);
            if let Some(without) = drop_default(current, mime, DESKTOP_ID) {
                updated = Some(without);
                removed[i] = true;
            }
        }
        if (updated.is_some() || raw_claims_flea(&content, &CLAIMED_MIMES, DESKTOP_ID))
            && let Err(refusal) = validate_prior_keys(&path, &content)
        {
            return vec![Err(refusal)];
        }
        if let Some(updated) = updated
            && let Err(e) = replace_file_versioned(&path, &version, &updated, Some(mode))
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
    xdg_mime_in(&["query", "default", mime], None)
}

// xdg-mime keeps its own stderr, so its complaint reaches the user and nothing here restates it.
pub(super) fn xdg_mime_in(
    args: &[&str],
    config_home_override: Option<&Path>,
) -> Result<String, Refusal> {
    let mut command = if args.first() == Some(&"query") {
        crate::backend::locale::command("xdg-mime")
    } else {
        Command::new("xdg-mime")
    };
    if let Some(dir) = config_home_override {
        command.env("XDG_CONFIG_HOME", dir);
    }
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
