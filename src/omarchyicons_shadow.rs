// Standalone install.sh hicolor icon shadow clearing, rollback, and post-helper reconciliation.
use super::shadow_guard::{
    check_restore_blocked, restore_missing_from_stash, restore_standalone_shadows, SlotRestore,
};
use super::shadow_state::{
    has_stashed_icons, icon_fingerprint, is_omarchy_icon_symlink, lock_data_dir_before,
    read_manifest_icon_digests, read_regular_capped, read_unrendered, store_unrendered,
    unlink_omarchy_icon_symlink, write_stash, ManifestState, HICOLOR_ICONS, SHADOW_DIR, UNRENDERED,
};
use super::store::{icon_err, state_file, store_intent, StatePath};
use super::templates::{
    change_owned, inspect_regular_hash, template_hash, write_new, OwnedChange, TemplateHash,
};
use super::Site;
use crate::claims::shown_path;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct ClearedIcon {
    name: &'static str,
    target: PathBuf,
    stash: PathBuf,
    stash_shown: PathBuf,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct ClearedShadows {
    removed: Vec<ClearedIcon>,
    data_lock: Option<File>,
}

impl ClearedShadows {
    pub(super) fn changed(&self) -> bool {
        !self.removed.is_empty()
    }
}

#[derive(Default)]
pub(super) struct ReconcileSummary {
    pub(super) linked: usize,
    pub(super) restored: usize,
}

pub(super) fn missing_stashed_mask(site: &Site) -> [bool; 2] {
    let dir = site.state_dir.join(SHADOW_DIR);
    HICOLOR_ICONS.map(|(name, rel, _)| {
        dir.join(name).symlink_metadata().is_ok()
            && matches!(
                fs::symlink_metadata(site.data_home.join(rel)),
                Err(e) if e.kind() == ErrorKind::NotFound
            )
    })
}

pub(super) fn has_pending_stash_work(site: &Site) -> bool {
    let dir = site.state_dir.join(SHADOW_DIR);
    HICOLOR_ICONS.iter().any(|(name, rel, _)| {
        dir.join(name).symlink_metadata().is_ok()
            && !is_omarchy_icon_symlink(
                &site.data_home.join(rel),
                &site.omarchy_icons_dir.join(name),
            )
    })
}

pub(super) fn matching_manifest_regular<'a>(
    manifest: &'a ManifestState,
    name: &str,
    target: &Path,
) -> Option<&'a str> {
    let ManifestState::Present(map) = manifest else {
        return None;
    };
    map.get(name)
        .filter(|want| {
            matches!(
                inspect_regular_hash(target),
                Ok(TemplateHash::Regular(ref actual)) if actual == *want
            )
        })
        .map(String::as_str)
}

pub(super) fn format_mismatch_err(stash_shown: &Path, mismatched: &[String]) -> String {
    format!(
        "icons: kept backup in {} because {}",
        shown_path(stash_shown),
        mismatched.join("; ")
    )
}

pub(super) fn restore_locked_stashes(
    site: &Site,
    lock: &File,
    deadline: Instant,
) -> Result<usize, String> {
    if !has_stashed_icons(&site.state_dir) {
        return Ok(0);
    }
    let summary = restore_standalone_shadows(site, lock, deadline)?;
    check_restore_blocked(&summary)?;
    Ok(summary.restored)
}

pub(super) fn restore_if_stashed(site: &Site, deadline: Instant) -> Result<(), String> {
    if !has_stashed_icons(&site.state_dir) {
        return Ok(());
    }
    if let Some(lock) = super::store::lock_state_if_present(&site.state_dir, deadline)? {
        let _ = restore_locked_stashes(site, &lock, deadline)?;
    }
    Ok(())
}

pub(super) fn finish_claim_shadows(
    site: &Site,
    lock: &File,
    deadline: Instant,
    active_builtin: Option<&str>,
    cleared: &mut ClearedShadows,
    missing_before: [bool; 2],
) -> Result<ReconcileSummary, String> {
    match active_builtin {
        Some(set) => reconcile_after_helper(site, lock, deadline, set, cleared, missing_before),
        None => Ok(ReconcileSummary {
            linked: 0,
            restored: restore_locked_stashes(site, lock, deadline)?,
        }),
    }
}

pub(super) fn has_shadow_work(site: &Site, active_set: &str) -> bool {
    if has_pending_stash_work(site) {
        return true;
    }
    let ManifestState::Present(digests) = read_manifest_icon_digests(&site.data_home) else {
        return false;
    };
    let unrendered = read_unrendered(&site.state_dir);
    HICOLOR_ICONS.iter().any(|(name, rel, _)| {
        digests.get(name).is_some_and(|want| {
            let matches_file = matches!(
                inspect_regular_hash(&site.data_home.join(rel)),
                Ok(TemplateHash::Regular(ref actual)) if actual == want
            );
            matches_file
                && unrendered.get(*name) != Some(&icon_fingerprint(site, active_set, name, want))
        })
    })
}

pub(super) fn clear_standalone_shadows(
    site: &Site,
    lock: &File,
    mut pending_to_mark: Option<&StatePath>,
    deadline: Instant,
    active_set: &str,
    retry_settled: bool,
    cleared: &mut ClearedShadows,
) -> Result<(), String> {
    cleared.data_lock = lock_data_dir_before(&site.data_home, deadline, lock)?;
    let ManifestState::Present(digests) = read_manifest_icon_digests(&site.data_home) else {
        return Ok(());
    };
    let unrendered = if retry_settled {
        BTreeMap::new()
    } else {
        read_unrendered(&site.state_dir)
    };
    let stash_dir = state_file(lock, &site.state_dir, SHADOW_DIR);
    for (name, rel, _) in HICOLOR_ICONS {
        let Some(expected) = digests.get(name) else {
            continue;
        };
        if !retry_settled
            && unrendered.get(name) == Some(&icon_fingerprint(site, active_set, name, expected))
        {
            continue;
        }
        let target = site.data_home.join(rel);
        let Some(bytes) = read_regular_capped(&target) else {
            continue;
        };
        if template_hash(&bytes) != *expected {
            continue;
        }
        let had_prior_stash = stash_dir.anchored.join(name).symlink_metadata().is_ok();
        // Persist recoverable backup bytes and pending intent BEFORE unlinking the standalone static SVG.
        let stash_path = write_stash(&stash_dir, name, &bytes)?;
        if let Some(pending) = pending_to_mark.take()
            && let Err(err) = store_intent(pending, &BTreeMap::new(), false)
        {
            if !had_prior_stash {
                let _ = fs::remove_file(&stash_path);
                let _ = fs::remove_dir(&stash_dir.anchored);
            }
            return Err(err);
        }
        match change_owned(&target, expected, None) {
            Ok(OwnedChange::Applied(removed_bytes)) => {
                cleared.removed.push(ClearedIcon {
                    name,
                    target,
                    stash: stash_path,
                    stash_shown: stash_dir.shown.join(name),
                    bytes: removed_bytes,
                });
            }
            Ok(OwnedChange::Missing | OwnedChange::Custom) => {
                if !had_prior_stash {
                    let _ = fs::remove_file(&stash_path);
                    let _ = fs::remove_dir(&stash_dir.anchored);
                }
            }
            Err(err) => {
                if !had_prior_stash {
                    let _ = fs::remove_file(&stash_path);
                    let _ = fs::remove_dir(&stash_dir.anchored);
                }
                return Err(err);
            }
        }
    }
    #[cfg(test)]
    run_after_shadow_clear();
    Ok(())
}

#[cfg(test)]
thread_local! {
    static AFTER_SHADOW_CLEAR: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn set_after_shadow_clear(hook: impl FnOnce() + 'static) {
    AFTER_SHADOW_CLEAR.with_borrow_mut(|slot| {
        assert!(slot.replace(Box::new(hook)).is_none());
    });
}

#[cfg(test)]
fn run_after_shadow_clear() {
    if let Some(hook) = AFTER_SHADOW_CLEAR.with_borrow_mut(Option::take) {
        hook();
    }
}

fn restore_cleared_item(item: &ClearedIcon) -> Result<(), String> {
    if let Some(parent) = item.target.parent() {
        fs::create_dir_all(parent).map_err(|e| icon_err(parent, "created", &e))?;
    }
    if write_new(&item.target, &item.bytes)? {
        let _ = fs::remove_file(&item.stash);
        if let Some(dir) = item.stash.parent() {
            let _ = fs::remove_dir(dir);
        }
        Ok(())
    } else {
        Err(format!(
            "icons: {} is occupied; kept backup in {}",
            shown_path(&item.target),
            shown_path(&item.stash_shown)
        ))
    }
}

pub(super) fn reconcile_after_helper(
    site: &Site,
    lock: &File,
    deadline: Instant,
    active_set: &str,
    cleared: &mut ClearedShadows,
    missing_before: [bool; 2],
) -> Result<ReconcileSummary, String> {
    if !cleared.changed() && !has_stashed_icons(&site.state_dir) {
        return Ok(ReconcileSummary::default());
    }
    if cleared.data_lock.is_none() {
        cleared.data_lock = lock_data_dir_before(&site.data_home, deadline, lock)?;
    }
    let manifest = read_manifest_icon_digests(&site.data_home);
    let stash_dir = state_file(lock, &site.state_dir, SHADOW_DIR);
    let unrendered_path = state_file(lock, &site.state_dir, UNRENDERED);
    let mut unrendered = read_unrendered(&site.state_dir);
    let mut summary = ReconcileSummary::default();
    let (mut blocked, mut mismatched) = (Vec::new(), Vec::new());
    for (idx, (name, rel, embedded)) in HICOLOR_ICONS.into_iter().enumerate() {
        let was_cleared = cleared.removed.iter().any(|item| item.name == name);
        let stash = stash_dir.anchored.join(name);
        let stash_shown = stash_dir.shown.join(name);
        if !was_cleared && stash.symlink_metadata().is_err() {
            continue;
        }
        let target = site.data_home.join(rel);
        if is_omarchy_icon_symlink(&target, &site.omarchy_icons_dir.join(name)) {
            if was_cleared || missing_before[idx] {
                summary.linked += 1;
            }
            unrendered.remove(name);
            continue;
        }
        match fs::symlink_metadata(&target) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                match restore_missing_from_stash(site, &stash_dir, &manifest, name, rel, embedded)?
                {
                    SlotRestore::Restored(expected) => {
                        summary.restored += 1;
                        unrendered.insert(
                            name.to_string(),
                            icon_fingerprint(site, active_set, name, &expected),
                        );
                    }
                    SlotRestore::Retired => {
                        unrendered.remove(name);
                    }
                    SlotRestore::Blocked(msg) => blocked.push(msg),
                    SlotRestore::Mismatch(msg) => mismatched.push(msg),
                }
            }
            Ok(_) => {
                if let Some(expected) = matching_manifest_regular(&manifest, name, &target) {
                    let _ = fs::remove_file(&stash);
                    unrendered.insert(
                        name.to_string(),
                        icon_fingerprint(site, active_set, name, expected),
                    );
                } else {
                    blocked.push(format!(
                        "{} is occupied; kept backup in {}",
                        shown_path(&target),
                        shown_path(&stash_shown)
                    ));
                }
            }
            Err(e) => return Err(icon_err(&target, "inspected", &e)),
        }
    }
    let _ = fs::remove_dir(&stash_dir.anchored);
    store_unrendered(&unrendered_path, &unrendered)?;
    if !mismatched.is_empty() {
        return Err(format_mismatch_err(&stash_dir.shown, &mismatched));
    }
    if !blocked.is_empty() {
        return Err(format!(
            "icons: pending recovery; {}; retry once clear",
            blocked.join("; ")
        ));
    }
    Ok(summary)
}

pub(super) fn rollback_cleared_shadows(
    cleared: &ClearedShadows,
    site: &Site,
) -> Result<(), String> {
    let mut errs = Vec::new();
    for item in cleared.removed.iter().rev() {
        if let Err(e) =
            unlink_omarchy_icon_symlink(&item.target, &site.omarchy_icons_dir.join(item.name))
        {
            errs.push(e);
            continue;
        }
        if let Err(e) = restore_cleared_item(item) {
            errs.push(e);
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

pub(super) fn combine_shadow_rollback(
    undone: Result<(), String>,
    cleared: &ClearedShadows,
    site: &Site,
) -> Result<(), String> {
    match (undone, rollback_cleared_shadows(cleared, site)) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) | (Ok(()), Err(e)) => Err(e),
        (Err(a), Err(b)) => Err(format!("{a}; {b}")),
    }
}
