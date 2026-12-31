// Private 0700 XDG_CONFIG_HOME staging and single version-checked publish for mimeapps.list.
use super::drop::{
    all_handlers, has_indented_mime_entry, mime_entry_count, outside_claimed_matches_prior,
    prepend_default,
};
use super::mime::{CLAIMED_MIMES, TRASH_MIME, xdg_mime_in};
use super::rollback::{
    PriorMimeapps, PublishedMimeapps, post_setter_has_expected, snapshot_mimeapps,
};
use super::{DESKTOP_ID, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{
    VersionError, create_file_versioned, read_text_versioned, replace_file_versioned,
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
        let base = std::env::temp_dir();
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
                        dir.display(),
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
            .map_err(|e| format!("{} could not be created: {}", target.display(), io_message(&e)))?;
        file.write_all(content.as_bytes())
            .map_err(|e| format!("{} could not be written: {}", target.display(), io_message(&e)))
    }
}

impl Drop for StageDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn validate_prior_keys(path: &Path, content: &str) -> Result<(), Refusal> {
    let duplicated: Vec<&str> = CLAIMED_MIMES
        .iter()
        .copied()
        .filter(|&mime| mime_entry_count(content, mime) > 1)
        .collect();
    if !duplicated.is_empty() {
        return Err(format!(
            "{} lists {} more than once in [Default Applications]; combine duplicate entries into one line before running flea --default",
            path.display(),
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
            path.display(),
            indented.join(", ")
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
            xdg_mime_in(&["default", DESKTOP_ID, mime], Some(stage.path()))?;
            claimed_now.push(mime);
        }
    }
    let staged_path = stage.mimeapps();
    let (mut staged_text, _, staged_ver) =
        read_text_versioned(&staged_path, MIMEAPPS_MAX).map_err(|e| {
            if e.kind() == ErrorKind::InvalidData && e.to_string().contains("larger than") {
                format!(
                    "{} would exceed {} bytes after claiming defaults",
                    live_path.display(),
                    MIMEAPPS_MAX
                )
            } else {
                format!(
                    "xdg-mime default did not produce a valid staged mimeapps.list: {}",
                    io_message(&e)
                )
            }
        })?;
    if staged_ver.was_symlink {
        return Err(format!(
            "xdg-mime default produced a symlink instead of a regular file; {} left untouched",
            live_path.display()
        )
        .into());
    }
    validate_staged(live_path, prior_text, &staged_text, was, &claimed_now, tails)?;
    for (i, &mime) in CLAIMED_MIMES.iter().enumerate() {
        if !tails[i].is_empty() {
            staged_text = prepend_default(&staged_text, mime, DESKTOP_ID, &tails[i]);
        }
    }
    if staged_text.len() as u64 > MIMEAPPS_MAX {
        return Err(format!(
            "{} would exceed {} bytes after claiming defaults",
            live_path.display(),
            MIMEAPPS_MAX
        )
        .into());
    }
    Ok((staged_text, claimed_now))
}

fn validate_staged(
    live_path: &Path,
    prior_text: Option<&str>,
    staged_text: &str,
    was: &[String],
    claimed_now: &[&'static str],
    tails: &[Vec<String>; 2],
) -> Result<(), Refusal> {
    let bad_claimed: Vec<&str> = claimed_now
        .iter()
        .copied()
        .filter(|&mime| {
            let idx = usize::from(mime == TRASH_MIME);
            has_indented_mime_entry(staged_text, mime)
                || mime_entry_count(staged_text, mime) != 1
                || !post_setter_has_expected(staged_text, mime, &tails[idx])
        })
        .collect();
    if !bad_claimed.is_empty() {
        return Err(format!(
            "xdg-mime default produced unexpected or incomplete entries for {}; {} left untouched",
            bad_claimed.join(", "),
            live_path.display()
        )
        .into());
    }
    for (i, &mime) in CLAIMED_MIMES.iter().enumerate() {
        if was[i] == DESKTOP_ID {
            let prior_all = prior_text.map(|t| all_handlers(t, mime)).unwrap_or_default();
            let prior_count = prior_text.map(|t| mime_entry_count(t, mime)).unwrap_or(0);
            if all_handlers(staged_text, mime) != prior_all
                || mime_entry_count(staged_text, mime) != prior_count
            {
                return Err(format!(
                    "xdg-mime default altered untouched default for {}; {} left untouched",
                    mime,
                    live_path.display()
                )
                .into());
            }
        }
    }
    if !outside_claimed_matches_prior(prior_text.unwrap_or(""), staged_text, claimed_now) {
        return Err(format!(
            "xdg-mime default altered unrelated entries in staged mimeapps.list; {} left untouched",
            live_path.display()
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
        .map(|mime| (mime, prior_text_opt.map(|t| all_handlers(t, mime)).unwrap_or_default()))
        .collect();
    let map_err = |err: VersionError| -> Refusal {
        if err.is_conflict() {
            format!("{}: {}", path.display(), err.into_message()).into()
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
            let unchanged = matches!(
                snapshot_mimeapps(path),
                Ok(PriorMimeapps::Present {
                    content: now_text,
                    mode: now_mode,
                    version: now_ver,
                }) if now_ver == *prior_version && now_mode == *prior_mode && now_text == *prior_text
            );
            if !unchanged {
                return Err(format!(
                    "{} was replaced or modified concurrently; left untouched",
                    path.display()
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
