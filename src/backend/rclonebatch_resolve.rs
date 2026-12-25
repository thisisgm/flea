// Validate batch sources and attribute per-file copy and check outcomes fail-closed.
use super::BatchItem;
use crate::backend::jobwork::failures;
use crate::backend::menu_actions::validate_sources;
use crate::backend::rclonelog::Log;
use crate::backend::undo::ItemIdentity;
use std::path::PathBuf;

pub(super) fn validate_batch(
    items: Vec<BatchItem>,
    failed: &mut Vec<(PathBuf, ItemIdentity)>,
    errors: &mut Vec<String>,
) -> Vec<BatchItem> {
    let mut ready = Vec::with_capacity(items.len());
    for item in items {
        let source = flea::bytename::view(&item.path);
        let check = validate_sources(Some(&item.selected), &[source.to_path_buf()])
            .and_then(|()| item.selected[0].current())
            .and_then(|meta| {
                if meta.is_file() {
                    Ok(())
                } else {
                    Err(format!(
                        "Cannot send {} with rclone.",
                        flea::bytename::display(&item.path)
                    ))
                }
            });
        match check {
            Ok(()) => ready.push(item),
            Err(error) => {
                failed.extend(failures(&item.selected));
                errors.push(error);
            }
        }
    }
    ready
}

fn item_error(log: &Log, name: &str, remote: &str, checking: bool) -> Option<String> {
    let files = log.files.as_ref()?;
    if let Some(skip) = files.skipped.get(name) {
        Some(format!(
            "rclone skipped {} while sending {} to {}.",
            skip, name, remote
        ))
    } else if let Some(msg) = files.errors.get(name) {
        let prefix = if checking {
            format!("{} did not match on {}.", name, remote)
        } else {
            format!("Could not send {} to {}.", name, remote)
        };
        Some(format!("{} {}: {}", prefix, name, msg))
    } else {
        None
    }
}

// Batch fallback explanations must ignore unselected sibling skips in log.skipped.
fn batch_error(log: &Log, name: &str, remote: &str, checking: bool) -> String {
    let sentence = if checking {
        format!("{} did not match on {}.", name, remote)
    } else {
        format!("Could not send {} to {}.", name, remote)
    };
    log.explain(sentence)
}

pub fn resolve_copy(
    ok: bool,
    log: &Log,
    ready: Vec<BatchItem>,
    remote: &str,
    failed: &mut Vec<(PathBuf, ItemIdentity)>,
    errors: &mut Vec<String>,
) -> Vec<BatchItem> {
    let has_named = ready
        .iter()
        .any(|i| item_error(log, &i.name, remote, false).is_some());
    if ok && !has_named && !log.fatal_error {
        return ready;
    }
    let fallback_uncopied = log.fatal_error || (!ok && !has_named);
    let mut copied = Vec::new();
    let mut first_failed: Option<String> = None;
    let errors_before = errors.len();
    for item in ready {
        if let Some(err) = item_error(log, &item.name, remote, false) {
            failed.extend(failures(&item.selected));
            errors.push(err);
        } else if fallback_uncopied
            && !log
                .files
                .as_ref()
                .is_some_and(|files| files.copied.contains(&item.name))
        {
            if first_failed.is_none() {
                first_failed = Some(item.name.clone());
            }
            failed.extend(failures(&item.selected));
        } else {
            copied.push(item);
        }
    }
    if errors.len() == errors_before {
        let label = first_failed.as_deref().unwrap_or("selection");
        errors.push(batch_error(log, label, remote, false));
    }
    copied
}

pub fn resolve_check(
    ok: bool,
    log: &Log,
    ready: Vec<BatchItem>,
    remote: &str,
    failed: &mut Vec<(PathBuf, ItemIdentity)>,
    errors: &mut Vec<String>,
) {
    let mut unnamed = Vec::with_capacity(ready.len());
    let mut named_count = 0;
    for item in ready {
        if let Some(err) = item_error(log, &item.name, remote, true) {
            failed.extend(failures(&item.selected));
            errors.push(err);
            named_count += 1;
        } else {
            unnamed.push(item);
        }
    }
    if unnamed.is_empty() {
        return;
    }
    let accounted = |count: usize| {
        !log.fatal_error && (ok || named_count > 0) && log.matched_files == Some(count)
    };
    if accounted(unnamed.len()) {
        return;
    }
    let still_present = validate_batch(unnamed, failed, errors);
    if still_present.is_empty() || accounted(still_present.len()) {
        return;
    }
    let label = still_present[0].name.clone();
    for item in still_present {
        failed.extend(failures(&item.selected));
    }
    if !ok && named_count == 0 || log.fatal_error {
        errors.push(batch_error(log, &label, remote, true));
    } else {
        errors.push(format!("{} did not match on {}.", label, remote));
    }
}
