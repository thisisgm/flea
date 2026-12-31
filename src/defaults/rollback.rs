// Snapshot and single-stage, concurrent-edit-safe post-publish rollback for ~/.config/mimeapps.list.
use super::drop::{all_handlers, has_meaningful_content, rewrite_mime_handlers};
use super::{DESKTOP_ID, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{
    FileVersion, VersionError, read_text_versioned, remove_file_versioned, replace_file_versioned,
};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

// Bounded headroom above MIMEAPPS_MAX so rollback can still verify a concurrently expanded file.
const ROLLBACK_HEADROOM: u64 = 4096;

pub(super) enum PriorMimeapps {
    Absent,
    Present {
        content: String,
        mode: u32,
        version: FileVersion,
    },
}

pub(super) struct PublishedMimeapps {
    pub version: FileVersion,
    pub content: String,
    pub expected_keys: Vec<(&'static str, Vec<String>)>,
    pub skipped_keys: Vec<(&'static str, Vec<String>)>,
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

pub(super) fn rollback_published(
    path: &Path,
    prior: &PriorMimeapps,
    published: &PublishedMimeapps,
) -> Result<(), String> {
    match prior {
        PriorMimeapps::Absent => rollback_absent(path, published),
        PriorMimeapps::Present {
            content,
            mode,
            version,
        } => rollback_present(path, content, *mode, version, published),
    }
}

fn skipped_keys_intact(current: &str, skipped: &[(&'static str, Vec<String>)]) -> bool {
    skipped
        .iter()
        .all(|(mime, prior_all)| all_handlers(current, mime) == *prior_all)
}

fn rollback_absent(path: &Path, published: &PublishedMimeapps) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_message(&e)),
        Ok(meta) if !meta.file_type().is_file() => {
            return Err("path is no longer a regular file; left untouched".to_string());
        }
        Ok(_) => {}
    }
    let (current, current_mode, current_version) =
        read_text_versioned(path, MIMEAPPS_MAX + ROLLBACK_HEADROOM).map_err(|e| {
            format!(
                "could not verify current contents ({}); left untouched",
                io_message(&e)
            )
        })?;
    if current_version.was_symlink {
        return Err("path is no longer a regular file; left untouched".to_string());
    }
    if current_version == published.version && current == published.content {
        return remove_file_versioned(path, &published.version)
            .map_err(VersionError::into_message);
    }
    if !skipped_keys_intact(&current, &published.skipped_keys) {
        return Err("file was replaced or modified concurrently; left untouched".to_string());
    }
    let mut updated = current;
    let mut removed_any = false;
    let mut unverified = Vec::new();
    for (mime, _) in &published.expected_keys {
        let curr = all_handlers(&updated, mime);
        if curr.first().map(String::as_str) == Some(DESKTOP_ID) {
            updated = rewrite_mime_handlers(&updated, mime, &curr[1..]);
            removed_any = true;
        } else {
            unverified.push(*mime);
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
    replace_file_versioned(path, &current_version, &updated, Some(current_mode))
        .map(|_| ())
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
    published: &PublishedMimeapps,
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
    if current_version == published.version && current == published.content {
        return replace_file_versioned(path, &published.version, prior_text, Some(prior_mode))
            .map(|_| ())
            .map_err(VersionError::into_message);
    }
    if current == prior_text {
        return Ok(());
    }
    if !skipped_keys_intact(&current, &published.skipped_keys) {
        return Err("file was replaced or modified concurrently; left untouched".to_string());
    }
    let mut updated = current;
    let mut changed = false;
    let mut unverified = Vec::new();
    for (mime, expected_list) in &published.expected_keys {
        let prior_all = all_handlers(prior_text, mime);
        let curr = all_handlers(&updated, mime);
        if curr == prior_all {
            if curr.is_empty() {
                unverified.push(*mime);
            }
            continue;
        }
        if curr == *expected_list {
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
        unverified.push(*mime);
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
        .map(|_| ())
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
    fn post_publish_rollback_restores_exact_version_and_preserves_external_replacement() {
        let dir = TestDir::new("post-publish-rollback");
        let target = dir.file(
            "mimeapps.list",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n",
        );
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).expect("mode");
        let prior = snapshot_mimeapps(&target).ok().expect("prior");
        let PriorMimeapps::Present { version: prior_ver, .. } = &prior else {
            panic!("expected present prior");
        };
        let published_body = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;chosen.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\n";
        let pub_ver = replace_file_versioned(&target, prior_ver, published_body, Some(0o600))
            .expect("publish");
        let published = PublishedMimeapps {
            version: pub_ver,
            content: published_body.to_string(),
            expected_keys: vec![
                ("inode/directory", vec![DESKTOP_ID.to_string(), "chosen.desktop".to_string()]),
                ("x-scheme-handler/trash", vec![DESKTOP_ID.to_string(), "chosen.desktop".to_string()]),
            ],
            skipped_keys: Vec::new(),
        };
        rollback_published(&target, &prior, &published).expect("exact rollback");
        assert_eq!(
            fs::read_to_string(&target).expect("restored"),
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n"
        );
        assert_eq!(fs::metadata(&target).expect("meta").permissions().mode() & 0o777, 0o600);

        // If an external editor replaced the published file, rollback refuses without touching it.
        let repl = dir.file("mimeapps.list.editor", "[Default Applications]\ntext/plain=backup.desktop\n");
        fs::set_permissions(&repl, fs::Permissions::from_mode(0o600)).expect("repl mode");
        let repl_ino = fs::metadata(&repl).expect("repl meta").ino();
        fs::rename(&repl, &target).expect("rename");
        let err = rollback_published(&target, &prior, &published).expect_err("external replacement");
        assert!(err.contains("left untouched"), "{err}");
        let after = fs::metadata(&target).expect("after");
        assert_eq!(after.ino(), repl_ino);
        assert_eq!(after.permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&target).expect("body"), "[Default Applications]\ntext/plain=backup.desktop\n");
    }
}
