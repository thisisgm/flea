// Private 0700 XDG_CONFIG_HOME staging and single version-checked publish for mimeapps.list.
use super::drop::{
    has_indented_mime_entry, has_indented_section_header, has_malformed_defaults_header,
    mime_entry_count, outside_claimed_matches_prior, prepend_default, raw_default_entries,
    strict_claimed_handlers,
};
use super::mime::{CLAIMED_MIMES, ResolverBudget, TRASH_MIME, xdg_mime_in};
use super::rollback::{
    PriorMimeapps, PublishedMimeapps, post_setter_has_expected, prior_matches_live,
};
use super::{DESKTOP_ID, MIMEAPPS_MAX, Refusal};
use crate::claims::shown_path;
use crate::error::io_message;
use crate::userfile::{
    ReadTextError, VersionError, create_file_versioned, read_text_versioned,
    replace_file_versioned,
};
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

// Private 0700 staging XDG_CONFIG_HOME cleaned unconditionally on drop.
struct StageDir(PathBuf);

impl StageDir {
    fn new() -> Result<Self, String> {
        let raw_base = std::env::temp_dir();
        let base = if raw_base.is_relative() {
            std::env::current_dir()
                .map_err(|e| format!("current directory could not be read: {}", io_message(&e)))?
                .join(raw_base)
        } else {
            raw_base
        };
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for attempt in 0..32u32 {
            let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("flea-mime-stage-{pid}-{nanos}-{seq}-{attempt}"));
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {
                    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
                    return Ok(Self(dir));
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "{} could not be created: {}",
                        shown_path(&dir),
                        io_message(&e)
                    ));
                }
            }
        }
        Err("could not create a unique staging folder for mimeapps.list".to_string())
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn mimeapps(&self) -> PathBuf {
        self.0.join("mimeapps.list")
    }

    fn seed(&self, content: &str) -> Result<(), String> {
        let target = self.mimeapps();
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)
            .map_err(|e| format!("{} could not be created: {}", shown_path(&target), io_message(&e)))?;
        file.write_all(content.as_bytes())
            .map_err(|e| format!("{} could not be written: {}", shown_path(&target), io_message(&e)))
    }
}

impl Drop for StageDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn validate_prior_keys(path: &Path, content: &str) -> Result<(), Refusal> {
    if has_indented_section_header(content) {
        return Err(format!(
            "{} has an indented section header; align section headers at column 1 before running flea --default",
            shown_path(path)
        )
        .into());
    }
    if has_malformed_defaults_header(content) {
        return Err(format!(
            "{} has a malformed [Default Applications] header; use an exact [Default Applications] line before running flea --default",
            shown_path(path)
        )
        .into());
    }
    let duplicated: Vec<&str> = CLAIMED_MIMES
        .iter()
        .copied()
        .filter(|&mime| raw_default_entries(content, mime).len() > 1)
        .collect();
    if !duplicated.is_empty() {
        return Err(format!(
            "{} lists {} more than once in [Default Applications]; combine duplicate entries into one line before running flea --default",
            shown_path(path),
            duplicated.join(", ")
        )
        .into());
    }
    let indented: Vec<&str> = CLAIMED_MIMES
        .iter()
        .copied()
        .filter(|&mime| has_indented_mime_entry(content, mime))
        .collect();
    if !indented.is_empty() {
        return Err(format!(
            "{} has indented or padded {} entry in [Default Applications]; align it at column 1 before running flea --default",
            shown_path(path),
            indented.join(", ")
        )
        .into());
    }
    let malformed: Vec<&str> = CLAIMED_MIMES
        .iter()
        .copied()
        .filter(|&mime| {
            raw_default_entries(content, mime).len() == 1
                && strict_claimed_handlers(content, mime).is_none()
        })
        .collect();
    if !malformed.is_empty() {
        return Err(format!(
            "{} has malformed, padded, or escaped {} value in [Default Applications]; fix the entry before running flea --default",
            shown_path(path),
            malformed.join(", ")
        )
        .into());
    }
    Ok(())
}

pub(super) fn stage_claim(
    live_path: &Path,
    was: &[String],
    tails: &[Vec<String>; 2],
    prior: &PriorMimeapps,
    budget: &mut ResolverBudget,
) -> Result<(String, Vec<&'static str>), Refusal> {
    let stage = StageDir::new()?;
    let prior_text = match prior {
        PriorMimeapps::Present { content, .. } => {
            stage.seed(content)?;
            Some(content.as_str())
        }
        PriorMimeapps::Absent => None,
    };
    let mut claimed_now = Vec::with_capacity(CLAIMED_MIMES.len());
    for (i, &mime) in CLAIMED_MIMES.iter().enumerate() {
        if was[i] != DESKTOP_ID {
            xdg_mime_in(&["default", DESKTOP_ID, mime], Some(stage.path()), budget)?;
            claimed_now.push(mime);
        }
    }
    let staged_path = stage.mimeapps();
    let (staged_text, _, staged_ver) =
        read_text_versioned(&staged_path, MIMEAPPS_MAX).map_err(|e| match e {
            ReadTextError::TooLarge(limit) => format!(
                "{} would exceed {} bytes after claiming defaults",
                shown_path(live_path),
                limit
            ),
            ReadTextError::Io(err) => format!(
                "xdg-mime default did not produce a valid staged mimeapps.list: {}",
                io_message(&err)
            ),
        })?;
    if staged_ver.was_symlink {
        return Err(format!(
            "xdg-mime default produced a symlink instead of a regular file; {} left untouched",
            shown_path(live_path)
        )
        .into());
    }
    validate_staged(live_path, prior_text, &staged_text, was, &claimed_now, tails)?;
    // Compose the published file directly from prior_text so desktop-specific staging side effects
    // such as KDE's [Added Associations] edits never leak into live mimeapps.list.
    let mut final_text = prior_text.unwrap_or("").to_string();
    for &mime in &claimed_now {
        let idx = usize::from(mime == TRASH_MIME);
        final_text = prepend_default(&final_text, mime, DESKTOP_ID, &tails[idx]);
    }
    if final_text.len() as u64 > MIMEAPPS_MAX {
        return Err(format!(
            "{} would exceed {} bytes after claiming defaults",
            shown_path(live_path),
            MIMEAPPS_MAX
        )
        .into());
    }
    validate_claimed_and_skipped(live_path, prior_text, &final_text, was, &claimed_now, tails)?;
    Ok((final_text, claimed_now))
}

fn validate_claimed_and_skipped(
    live_path: &Path,
    prior_text: Option<&str>,
    candidate: &str,
    was: &[String],
    claimed_now: &[&'static str],
    tails: &[Vec<String>; 2],
) -> Result<(), Refusal> {
    if has_indented_section_header(candidate) || has_malformed_defaults_header(candidate) {
        return Err(format!(
            "xdg-mime default produced an indented or malformed section header in staged mimeapps.list; {} left untouched",
            shown_path(live_path)
        )
        .into());
    }
    let bad_claimed: Vec<&str> = claimed_now
        .iter()
        .copied()
        .filter(|&mime| {
            let idx = usize::from(mime == TRASH_MIME);
            has_indented_mime_entry(candidate, mime)
                || mime_entry_count(candidate, mime) != 1
                || !post_setter_has_expected(candidate, mime, &tails[idx])
        })
        .collect();
    if !bad_claimed.is_empty() {
        return Err(format!(
            "xdg-mime default produced unexpected or incomplete entries for {}; {} left untouched",
            bad_claimed.join(", "),
            shown_path(live_path)
        )
        .into());
    }
    for (i, &mime) in CLAIMED_MIMES.iter().enumerate() {
        if was[i] == DESKTOP_ID {
            let prior_raw = prior_text
                .map(|t| raw_default_entries(t, mime))
                .unwrap_or_default();
            if raw_default_entries(candidate, mime) != prior_raw {
                return Err(format!(
                    "xdg-mime default altered untouched default for {}; {} left untouched",
                    mime,
                    shown_path(live_path)
                )
                .into());
            }
        }
    }
    Ok(())
}

fn validate_staged(
    live_path: &Path,
    prior_text: Option<&str>,
    staged_text: &str,
    was: &[String],
    claimed_now: &[&'static str],
    tails: &[Vec<String>; 2],
) -> Result<(), Refusal> {
    validate_claimed_and_skipped(live_path, prior_text, staged_text, was, claimed_now, tails)?;
    if !outside_claimed_matches_prior(prior_text.unwrap_or(""), staged_text, claimed_now) {
        return Err(format!(
            "xdg-mime default altered unrelated entries in staged mimeapps.list; {} left untouched",
            shown_path(live_path)
        )
        .into());
    }
    Ok(())
}

pub(super) fn publish_claim(
    path: &Path,
    prior: &PriorMimeapps,
    final_text: String,
    claimed_now: &[&'static str],
    tails: &[Vec<String>; 2],
) -> Result<Option<PublishedMimeapps>, Refusal> {
    let expected_keys = claimed_now
        .iter()
        .map(|&mime| {
            let idx = usize::from(mime == TRASH_MIME);
            let mut exp = Vec::with_capacity(1 + tails[idx].len());
            exp.push(DESKTOP_ID.to_string());
            exp.extend(tails[idx].iter().cloned());
            (mime, exp)
        })
        .collect();
    let prior_text_opt = match prior {
        PriorMimeapps::Present { content, .. } => Some(content.as_str()),
        PriorMimeapps::Absent => None,
    };
    let skipped_keys = CLAIMED_MIMES
        .iter()
        .copied()
        .filter(|mime| !claimed_now.contains(mime))
        .map(|mime| {
            (
                mime,
                prior_text_opt
                    .map(|t| raw_default_entries(t, mime))
                    .unwrap_or_default(),
            )
        })
        .collect();
    let map_err = |err: VersionError| -> Refusal {
        if err.is_conflict() {
            format!("{}: {}", shown_path(path), err.into_message()).into()
        } else {
            err.into_message().into()
        }
    };
    let version = match prior {
        PriorMimeapps::Absent => create_file_versioned(path, &final_text).map_err(map_err)?,
        PriorMimeapps::Present {
            content: prior_text,
            mode: prior_mode,
            version: prior_version,
        } => {
            if !prior_matches_live(path, prior) {
                return Err(format!(
                    "{} was replaced or modified concurrently; left untouched",
                    shown_path(path)
                )
                .into());
            }
            if final_text == *prior_text {
                return Ok(None);
            }
            replace_file_versioned(path, prior_version, &final_text, Some(*prior_mode))
                .map_err(map_err)?
        }
    };
    Ok(Some(PublishedMimeapps {
        version,
        content: final_text,
        expected_keys,
        skipped_keys,
    }))
}
