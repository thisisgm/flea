// Snapshot and single-stage, concurrent-edit-safe post-publish rollback for ~/.config/mimeapps.list.
use super::drop::{
    all_handlers, has_indented_mime_entry, has_meaningful_content, mime_entry_count,
    raw_default_entries, rewrite_mime_handlers,
};
use super::{DESKTOP_ID, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{
    FileVersion, VersionError, read_text_versioned, remove_file_versioned, replace_file_versioned,
};
use std::collections::HashSet;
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

fn read_err(path: &Path, msg: &str) -> String {
    format!("{} could not be read: {}", path.display(), msg)
}

pub(super) fn snapshot_mimeapps(path: &Path) -> Result<PriorMimeapps, Refusal> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(PriorMimeapps::Absent),
        Err(e) => Err(read_err(path, &io_message(&e)).into()),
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
                return Err(read_err(path, &io_message(&e)).into());
            }
            let (content, mode, version) =
                read_text_versioned(path, MIMEAPPS_MAX).map_err(|e| read_err(path, &e.message()))?;
            Ok(PriorMimeapps::Present {
                content,
                mode,
                version,
            })
        }
    }
}

pub(super) fn prior_matches_live(path: &Path, prior: &PriorMimeapps) -> bool {
    match (prior, snapshot_mimeapps(path)) {
        (PriorMimeapps::Absent, Ok(PriorMimeapps::Absent)) => true,
        (
            PriorMimeapps::Present {
                content: prior_text,
                mode: prior_mode,
                version: prior_ver,
            },
            Ok(PriorMimeapps::Present {
                content: now_text,
                mode: now_mode,
                version: now_ver,
            }),
        ) => now_ver == *prior_ver && now_mode == *prior_mode && now_text == *prior_text,
        _ => false,
    }
}

pub(super) fn published_matches_live(path: &Path, published: &PublishedMimeapps) -> bool {
    matches!(
        snapshot_mimeapps(path),
        Ok(PriorMimeapps::Present {
            content,
            version,
            ..
        }) if version == published.version && content == published.content
    )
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
        .all(|(mime, expected_raw)| raw_default_entries(current, mime) == *expected_raw)
}

// True when `curr_tail` is a non-empty, duplicate-free reorder or subset of `old_tail` in O(M) time.
fn is_strict_tail_subset(old_tail: &[String], curr_tail: &[String]) -> bool {
    if curr_tail.is_empty() || curr_tail.len() > old_tail.len() {
        return false;
    }
    let mut old_set: HashSet<&str> = HashSet::with_capacity(old_tail.len());
    for item in old_tail {
        old_set.insert(item.as_str());
    }
    old_set.remove(DESKTOP_ID);
    curr_tail.iter().all(|h| old_set.remove(h.as_str()))
}

fn surgical_plan_absent(
    current: &str,
    published: &PublishedMimeapps,
) -> Option<Vec<(&'static str, Vec<String>)>> {
    if published.expected_keys.is_empty() || !skipped_keys_intact(current, &published.skipped_keys)
    {
        return None;
    }
    let mut plan = Vec::with_capacity(published.expected_keys.len());
    for (mime, expected_list) in &published.expected_keys {
        if has_indented_mime_entry(current, mime) || mime_entry_count(current, mime) != 1 {
            return None;
        }
        let curr = all_handlers(current, mime);
        if !curr.starts_with(expected_list) {
            return None;
        }
        plan.push((*mime, curr[expected_list.len()..].to_vec()));
    }
    Some(plan)
}

fn surgical_plan_present(
    current: &str,
    prior_text: &str,
    published: &PublishedMimeapps,
) -> Option<Vec<(&'static str, Vec<String>)>> {
    if published.expected_keys.is_empty() || !skipped_keys_intact(current, &published.skipped_keys)
    {
        return None;
    }
    let mut plan = Vec::with_capacity(published.expected_keys.len());
    for (mime, expected_list) in &published.expected_keys {
        if has_indented_mime_entry(current, mime) || mime_entry_count(current, mime) != 1 {
            return None;
        }
        let curr = all_handlers(current, mime);
        let prior_all = all_handlers(prior_text, mime);
        if curr.starts_with(expected_list) {
            let mut restored = prior_all;
            restored.extend_from_slice(&curr[expected_list.len()..]);
            plan.push((*mime, restored));
            continue;
        }
        let prior_tail = &expected_list[1..];
        if !prior_tail.is_empty()
            && prior_all.first().map(String::as_str) != Some(DESKTOP_ID)
            && curr.first().map(String::as_str) == Some(DESKTOP_ID)
            && is_strict_tail_subset(prior_tail, &curr[1..])
        {
            plan.push((*mime, curr[1..].to_vec()));
            continue;
        }
        return None;
    }
    Some(plan)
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
                e.message()
            )
        })?;
    if current_version.was_symlink {
        return Err("path is no longer a regular file; left untouched".to_string());
    }
    if current_version == published.version && current == published.content {
        return remove_file_versioned(path, &published.version)
            .map_err(VersionError::into_message);
    }
    let Some(plan) = surgical_plan_absent(&current, published) else {
        return Err("file was replaced or modified concurrently; left untouched".to_string());
    };
    let mut updated = current;
    for (mime, handlers) in &plan {
        updated = rewrite_mime_handlers(&updated, mime, handlers);
    }
    if !has_meaningful_content(&updated) {
        return remove_file_versioned(path, &current_version).map_err(VersionError::into_message);
    }
    if updated.len() as u64 > MIMEAPPS_MAX {
        return Err("surgical rollback would exceed 1 MiB; left untouched".to_string());
    }
    replace_file_versioned(path, &current_version, &updated, Some(current_mode))
        .map(|_| ())
        .map_err(VersionError::into_message)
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
                e.message()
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
    let Some(plan) = surgical_plan_present(&current, prior_text, published) else {
        return Err("file was replaced or modified concurrently; left untouched".to_string());
    };
    let mut updated = current;
    for (mime, handlers) in &plan {
        updated = rewrite_mime_handlers(&updated, mime, handlers);
    }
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
    .map_err(VersionError::into_message)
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

    #[test]
    fn strict_tail_subset_rejects_large_disjoint_and_late_mismatch_in_linear_time() {
        let count = 60_000usize;
        let old_tail: Vec<String> = (0..count).map(|i| format!("old{i}.desktop")).collect();
        let disjoint_tail: Vec<String> = (0..count).map(|i| format!("new{i}.desktop")).collect();
        let mut late_mismatch = old_tail.clone();
        late_mismatch[count - 1] = "kate.desktop".to_string();
        let started = std::time::Instant::now();
        assert!(!is_strict_tail_subset(&old_tail, &disjoint_tail));
        assert!(!is_strict_tail_subset(&old_tail, &late_mismatch));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "60,000-ID tail subset check took {:?}",
            started.elapsed()
        );
    }
}
