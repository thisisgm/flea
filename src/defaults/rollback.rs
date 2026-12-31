// Snapshot and exact-stage, concurrent-edit-safe rollback for ~/.config/mimeapps.list.
use super::drop::{
    all_handlers, has_meaningful_content, outside_claimed_matches_prior, rewrite_mime_handlers,
    user_handlers,
};
use super::{DESKTOP_ID, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{
    FileVersion, VersionError, read_text_versioned, remove_file_versioned, replace_file_versioned,
    restore_file_mode_versioned,
};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

// Bounded headroom above MIMEAPPS_MAX so rollback can still verify a file pushed just past 1 MiB by our own xdg-mime writes.
const ROLLBACK_HEADROOM: u64 = 4096;

pub(super) enum PriorMimeapps {
    Absent,
    Present {
        content: String,
        mode: u32,
        version: FileVersion,
    },
}

pub(super) fn versioned_op(stage: &mut ClaimStage, res: Result<(), VersionError>) -> Result<(), Refusal> {
    res.map_err(|err| {
        if err.is_conflict() {
            *stage = ClaimStage::Untouched;
        }
        err.into_message().into()
    })
}

pub(super) enum ClaimStage {
    Untouched,
    Setters {
        succeeded: Vec<&'static str>,
        failed: Option<&'static str>,
    },
    Published {
        expected_content: String,
        expected_keys: Vec<(&'static str, Vec<String>)>,
    },
}

impl ClaimStage {
    fn has_verified_write(&self) -> bool {
        match self {
            ClaimStage::Untouched => false,
            ClaimStage::Setters { succeeded, .. } => !succeeded.is_empty(),
            ClaimStage::Published { expected_keys, .. } => !expected_keys.is_empty(),
        }
    }

    fn claimed_mimes(&self) -> Vec<&'static str> {
        match self {
            ClaimStage::Untouched => Vec::new(),
            ClaimStage::Setters { succeeded, failed } => {
                let mut out = succeeded.clone();
                if let Some(mime) = failed {
                    out.push(*mime);
                }
                out
            }
            ClaimStage::Published { expected_keys, .. } => {
                expected_keys.iter().map(|(mime, _)| *mime).collect()
            }
        }
    }
}

fn read_err(path: &Path, e: &std::io::Error) -> String {
    format!("{} could not be read: {}", path.display(), io_message(e))
}

pub(super) fn snapshot_mimeapps(path: &Path) -> Result<PriorMimeapps, Refusal> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(PriorMimeapps::Absent),
        Err(e) => Err(read_err(path, &e).into()),
        Ok(lmeta) => {
            if lmeta.file_type().is_symlink()
                && let Err(e) = fs::metadata(path)
            {
                if e.kind() == ErrorKind::NotFound {
                    return Err(format!(
                        "{} is a dangling symlink; fix or remove it before changing defaults",
                        path.display()
                    )
                    .into());
                }
                return Err(read_err(path, &e).into());
            }
            let (content, mode, version) =
                read_text_versioned(path, MIMEAPPS_MAX).map_err(|e| read_err(path, &e))?;
            Ok(PriorMimeapps::Present {
                content,
                mode,
                version,
            })
        }
    }
}

pub(super) fn target_matches_prior(prior: &PriorMimeapps, post: &FileVersion) -> bool {
    match prior {
        PriorMimeapps::Absent => !post.was_symlink,
        PriorMimeapps::Present { version, .. } => {
            post.was_symlink == version.was_symlink
                && (!version.was_symlink || post.real_path == version.real_path)
        }
    }
}

pub(super) fn post_setter_has_expected(text: &str, mime: &str, tail: &[String]) -> bool {
    let curr = all_handlers(text, mime);
    if curr.len() == 1 && curr[0] == DESKTOP_ID {
        return true;
    }
    !tail.is_empty()
        && curr.len() == 1 + tail.len()
        && curr[0] == DESKTOP_ID
        && curr[1..] == *tail
}

pub(super) fn rollback_mimeapps(
    path: &Path,
    prior: &PriorMimeapps,
    stage: &ClaimStage,
) -> Result<(), String> {
    if matches!(stage, ClaimStage::Untouched) {
        return Ok(());
    }
    match prior {
        PriorMimeapps::Absent => rollback_absent(path, stage),
        PriorMimeapps::Present {
            content,
            mode,
            version,
        } => rollback_present(path, content, *mode, version, stage),
    }
}

fn expected_setter_lists(prior_text: &str, mime: &str) -> (Vec<String>, Option<Vec<String>>) {
    let just_flea = vec![DESKTOP_ID.to_string()];
    let tail = user_handlers(prior_text, mime, DESKTOP_ID);
    let with_tail = (!tail.is_empty()).then(|| {
        let mut list = Vec::with_capacity(1 + tail.len());
        list.push(DESKTOP_ID.to_string());
        list.extend(tail);
        list
    });
    (just_flea, with_tail)
}

fn key_matches_setter_write(prior_text: &str, mime: &str, curr: &[String]) -> bool {
    let (just_flea, with_tail) = expected_setter_lists(prior_text, mime);
    curr == just_flea.as_slice() || with_tail.as_deref() == Some(curr)
}

fn matches_expected_stage(prior_text: &str, current: &str, stage: &ClaimStage) -> bool {
    match stage {
        ClaimStage::Untouched => false,
        ClaimStage::Published {
            expected_content,
            expected_keys,
        } => {
            let claimed: Vec<&str> = expected_keys.iter().map(|(mime, _)| *mime).collect();
            current == expected_content
                && outside_claimed_matches_prior(prior_text, current, &claimed)
        }
        ClaimStage::Setters { succeeded, failed } => {
            let claimed = stage.claimed_mimes();
            if !outside_claimed_matches_prior(prior_text, current, &claimed) {
                return false;
            }
            for &mime in succeeded {
                let curr = all_handlers(current, mime);
                if !key_matches_setter_write(prior_text, mime, &curr) {
                    return false;
                }
            }
            if let Some(mime) = failed {
                let curr = all_handlers(current, mime);
                let prior_all = all_handlers(prior_text, mime);
                if curr != prior_all && !key_matches_setter_write(prior_text, mime, &curr) {
                    return false;
                }
            }
            true
        }
    }
}

fn key_matches_stage_write(
    prior_text: &str,
    mime: &str,
    curr: &[String],
    stage: &ClaimStage,
) -> bool {
    match stage {
        ClaimStage::Untouched => false,
        ClaimStage::Setters { .. } => key_matches_setter_write(prior_text, mime, curr),
        ClaimStage::Published { expected_keys, .. } => expected_keys
            .iter()
            .find(|(k, _)| *k == mime)
            .is_some_and(|(_, exp)| curr == exp.as_slice()),
    }
}

fn rollback_absent(path: &Path, stage: &ClaimStage) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_message(&e)),
        Ok(meta) if !meta.file_type().is_file() => {
            return Err("path is no longer a regular file; left untouched".to_string());
        }
        Ok(_) => {}
    }
    let (current, _mode, current_version) =
        read_text_versioned(path, MIMEAPPS_MAX + ROLLBACK_HEADROOM).map_err(|e| {
            format!(
                "could not verify current contents ({}); left untouched",
                io_message(&e)
            )
        })?;
    if current_version.was_symlink {
        return Err("path is no longer a regular file; left untouched".to_string());
    }
    let mut updated = current;
    let mut removed_any = false;
    let mut unverified = Vec::new();
    for mime in stage.claimed_mimes() {
        let curr = all_handlers(&updated, mime);
        if curr.is_empty() {
            continue;
        }
        if curr.first().map(String::as_str) == Some(DESKTOP_ID) {
            updated = rewrite_mime_handlers(&updated, mime, &curr[1..]);
            removed_any = true;
        } else {
            unverified.push(mime);
        }
    }
    if !removed_any {
        return Err(
            "file was created or modified concurrently and does not carry Flea's entries; left untouched"
                .to_string(),
        );
    }
    if !has_meaningful_content(&updated) && unverified.is_empty() {
        return remove_file_versioned(path, &current_version).map_err(VersionError::into_message);
    }
    if updated.len() as u64 > MIMEAPPS_MAX {
        return Err("surgical rollback would exceed 1 MiB; left untouched".to_string());
    }
    replace_file_versioned(path, &current_version, &updated, None)
        .map_err(VersionError::into_message)?;
    if !unverified.is_empty() {
        return Err(format!(
            "concurrent edits to {} left untouched",
            unverified.join(", ")
        ));
    }
    Ok(())
}

fn rollback_present(
    path: &Path,
    prior_text: &str,
    prior_mode: u32,
    prior_version: &FileVersion,
    stage: &ClaimStage,
) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err("file was removed concurrently; left untouched".to_string());
        }
        Err(e) => return Err(io_message(&e)),
        Ok(lmeta) => {
            if lmeta.file_type().is_symlink() != prior_version.was_symlink {
                return Err("path file type changed concurrently; left untouched".to_string());
            }
            if prior_version.was_symlink {
                if !fs::metadata(path).is_ok_and(|m| m.is_file()) {
                    return Err(
                        "symlink target is no longer a regular file; left untouched".to_string(),
                    );
                }
            } else if !lmeta.file_type().is_file() {
                return Err("path is no longer a regular file; left untouched".to_string());
            }
        }
    }
    let (current, current_mode, current_version) =
        read_text_versioned(path, MIMEAPPS_MAX + ROLLBACK_HEADROOM).map_err(|e| {
            format!(
                "could not verify current contents ({}); left untouched",
                io_message(&e)
            )
        })?;
    if prior_version.was_symlink && current_version.real_path != prior_version.real_path {
        return Err("symlink target changed concurrently; left untouched".to_string());
    }
    if current == prior_text {
        if current_version.dev == prior_version.dev && current_version.ino == prior_version.ino {
            return Ok(());
        }
        if stage.has_verified_write() && matches_expected_stage(prior_text, &current, stage) {
            return restore_file_mode_versioned(
                path,
                &current_version,
                current_mode & prior_mode,
            )
            .map_err(VersionError::into_message);
        }
        return Err("file was replaced concurrently; left untouched".to_string());
    }
    if matches_expected_stage(prior_text, &current, stage) {
        return replace_file_versioned(path, &current_version, prior_text, Some(prior_mode))
            .map_err(VersionError::into_message);
    }
    let mut updated = current;
    let mut changed = false;
    let mut unverified = Vec::new();
    for mime in stage.claimed_mimes() {
        let prior_all = all_handlers(prior_text, mime);
        let curr = all_handlers(&updated, mime);
        if curr == prior_all {
            if curr.is_empty() && matches!(stage, ClaimStage::Published { .. }) {
                unverified.push(mime);
            }
            continue;
        }
        if key_matches_stage_write(prior_text, mime, &curr, stage) {
            updated = rewrite_mime_handlers(&updated, mime, &prior_all);
            changed = true;
            continue;
        }
        if prior_all.first().map(String::as_str) != Some(DESKTOP_ID)
            && curr.first().map(String::as_str) == Some(DESKTOP_ID)
        {
            updated = rewrite_mime_handlers(&updated, mime, &curr[1..]);
            changed = true;
            continue;
        }
        unverified.push(mime);
    }
    if changed {
        if updated.len() as u64 > MIMEAPPS_MAX {
            return Err("surgical rollback would exceed 1 MiB; left untouched".to_string());
        }
        replace_file_versioned(
            path,
            &current_version,
            &updated,
            Some(current_mode & prior_mode),
        )
        .map_err(VersionError::into_message)?;
    }
    if !unverified.is_empty() {
        return Err(format!(
            "concurrent edits to {} left untouched",
            unverified.join(", ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn version_conflict_disarms_stage_and_preserves_replacement_inode() {
        let dir = TestDir::new("version-conflict-disarm");
        let target = dir.file("mimeapps.list", "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\n");
        let (_, _, stale_ver) = read_text_versioned(&target, MIMEAPPS_MAX).expect("read");
        let repl = dir.file("mimeapps.list.editor", "[Default Applications]\ntext/plain=backup.desktop\n");
        fs::set_permissions(&repl, fs::Permissions::from_mode(0o600)).expect("mode");
        let repl_ino = fs::metadata(&repl).expect("meta").ino();
        fs::rename(&repl, &target).expect("rename");

        let mut stage = ClaimStage::Setters { succeeded: vec!["inode/directory"], failed: None };
        let err = versioned_op(&mut stage, replace_file_versioned(&target, &stale_ver, "new\n", Some(0o644)));
        assert!(err.is_err() && matches!(stage, ClaimStage::Untouched));
        let mut stage2 = ClaimStage::Setters { succeeded: vec!["inode/directory"], failed: None };
        let err2 = versioned_op(&mut stage2, restore_file_mode_versioned(&target, &stale_ver, 0o644));
        assert!(err2.is_err() && matches!(stage2, ClaimStage::Untouched));
        let meta = fs::metadata(&target).expect("after");
        assert_eq!(meta.ino(), repl_ino);
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&target).expect("body"), "[Default Applications]\ntext/plain=backup.desktop\n");
    }
}
