// Dangling-link redraw guards, stash restoration, and release finalization for standalone shadows.
use super::shadow::{format_mismatch_err, matching_manifest_regular};
use super::shadow_state::{
    has_any_omarchy_icon_symlink, has_stashed_icons, is_missing_err, is_omarchy_icon_symlink,
    lock_data_dir_before, read_manifest_icon_digests, read_regular_capped, read_set_name_file,
    read_theme_unpacked_icons, ManifestState, ThemeSetRead, HICOLOR_ICONS, MANIFEST_REL,
    SHADOW_DIR,
};
use super::state::{format_release_ok, plural};
use super::store::{
    check_existing_dir, helper_deadline, icon_err, run_helper_before, state_file, StatePath,
};
use super::templates::{template_hash, write_new};
use super::{Site, HELPER, NO_RECORD, SETS};
use crate::claims::shown_path;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;
use std::time::Instant;

fn is_dangling_foreign_link(target: &Path, expected_omarchy: &Path) -> bool {
    fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_symlink())
        && fs::metadata(target).is_err()
        && !is_omarchy_icon_symlink(target, expected_omarchy)
}

pub(super) fn has_dangling_foreign_hicolor_link(site: &Site, file_tpl: &str) -> bool {
    let Some((name, rel, _)) = HICOLOR_ICONS
        .iter()
        .find(|(name, _, _)| file_tpl.strip_suffix(".tpl") == Some(*name))
    else {
        return false;
    };
    is_dangling_foreign_link(
        &site.data_home.join(rel),
        &site.omarchy_icons_dir.join(name),
    )
}

fn is_safe_set_segment(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\0')
}

fn push_unique(sets: &mut Vec<String>, set: String) {
    if !sets.contains(&set) {
        sets.push(set);
    }
}

fn probe_drawable_dir(dir: &Path, name: &str, target: &Path) -> Result<(), String> {
    let tpl = format!("{name}.tpl");
    for candidate in [dir.join(&tpl), dir.join(name)] {
        match fs::symlink_metadata(&candidate) {
            Ok(_) => {
                return Err(format!(
                    "icons: refused to run {HELPER} because dangling symlink {} would be overwritten by {}",
                    shown_path(target),
                    shown_path(&candidate)
                ));
            }
            Err(e) if is_missing_err(&e) => continue,
            Err(_) => {
                return Err(format!(
                    "icons: refused to run {HELPER} because dangling symlink {} cannot be ruled safe against unreadable {}",
                    shown_path(target),
                    shown_path(dir)
                ));
            }
        }
    }
    Ok(())
}

fn collect_redraw_sets(site: &Site, target: &Path) -> Result<(Vec<String>, bool, bool), String> {
    let mut sets = Vec::with_capacity(SETS.len() + 4);
    let (mut probe_unpacked_dir, mut probe_icon_roots) = (false, false);
    let mut add_named = |raw: String, normalized: String| -> Result<(), String> {
        if !is_safe_set_segment(&normalized) {
            return Err(format!(
                "icons: refused to run {HELPER} because dangling symlink {} cannot be ruled safe against icon set {raw:?}",
                shown_path(target)
            ));
        }
        push_unique(&mut sets, normalized);
        if is_safe_set_segment(&raw) {
            push_unique(&mut sets, raw);
        }
        Ok(())
    };
    match read_set_name_file(&site.set_name, true) {
        ThemeSetRead::Missing => {}
        ThemeSetRead::Empty => probe_icon_roots = true,
        ThemeSetRead::Named { raw, normalized } => add_named(raw, normalized)?,
        ThemeSetRead::Dir | ThemeSetRead::Unreadable => {
            return Err(format!(
                "icons: refused to run {HELPER} because dangling symlink {} cannot be ruled safe with unreadable {}",
                shown_path(target),
                shown_path(&site.set_name)
            ));
        }
    }
    match read_theme_unpacked_icons(site) {
        ThemeSetRead::Missing => {}
        ThemeSetRead::Empty => probe_icon_roots = true,
        ThemeSetRead::Dir => probe_unpacked_dir = true,
        ThemeSetRead::Named { raw, normalized } => add_named(raw, normalized)?,
        ThemeSetRead::Unreadable => {
            return Err(format!(
                "icons: refused to run {HELPER} because dangling symlink {} cannot be ruled safe with unreadable theme icon set",
                shown_path(target)
            ));
        }
    }
    for set in SETS {
        push_unique(&mut sets, set.to_string());
    }
    Ok((sets, probe_unpacked_dir, probe_icon_roots))
}

pub(super) fn guard_dangling_foreign_redraw(site: &Site) -> Result<(), String> {
    for (name, rel, _) in HICOLOR_ICONS {
        let target = site.data_home.join(rel);
        if !is_dangling_foreign_link(&target, &site.omarchy_icons_dir.join(name)) {
            continue;
        }
        let (sets, probe_unpacked_dir, probe_icon_roots) = collect_redraw_sets(site, &target)?;
        if probe_icon_roots {
            probe_drawable_dir(&site.user_root, name, &target)?;
            probe_drawable_dir(&site.omarchy_root.join("icons"), name, &target)?;
        }
        for set in &sets {
            probe_drawable_dir(&site.user_root.join(set), name, &target)?;
            probe_drawable_dir(&site.omarchy_root.join("icons").join(set), name, &target)?;
        }
        if let Some(current_dir) = site.set_name.parent() {
            probe_drawable_dir(&current_dir.join("theme/icons"), name, &target)?;
            if probe_unpacked_dir {
                probe_drawable_dir(&current_dir.join("theme/unpacked/icons"), name, &target)?;
            }
        }
    }
    Ok(())
}

pub(super) fn pending_shadow_notes(site: &Site) -> Vec<String> {
    let dir = site.state_dir.join(SHADOW_DIR);
    let mut notes = Vec::new();
    for (name, rel, _) in HICOLOR_ICONS {
        let target = site.data_home.join(rel);
        let stash = dir.join(name);
        if stash.symlink_metadata().is_ok() {
            notes.push(format!(
                "{} (backup in {})",
                shown_path(&target),
                shown_path(&stash)
            ));
        } else if is_omarchy_icon_symlink(&target, &site.omarchy_icons_dir.join(name)) {
            notes.push(format!("{} still links to Omarchy", shown_path(&target)));
        }
    }
    notes
}

fn format_pending_no_helper(removed: usize, custom: usize, notes: &[String]) -> String {
    let detail = notes.join("; ");
    let tail = format!("pending icon restore ({detail}; {HELPER} is not installed)");
    match (removed, custom) {
        (0, 0) => format!("icons: {tail}, kept record"),
        (0, c) => format!(
            "icons: left {c} user-modified template{} alone; {tail}",
            plural(c)
        ),
        (r, 0) => format!("icons: removed {r} template{}; {tail}", plural(r)),
        (r, c) => format!(
            "icons: removed {r} template{}, left {c} user-modified template{} alone; {tail}",
            plural(r),
            plural(c)
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finish_release_shadows(
    site: &Site,
    lock: &File,
    record_path: &StatePath,
    pending: &StatePath,
    deadline: Instant,
    removed: usize,
    custom: usize,
    helper_ran: bool,
) -> Result<String, String> {
    let mut restored = 0;
    if helper_ran {
        let summary = restore_standalone_shadows(site, lock, deadline)?;
        if !summary.blocked.is_empty() {
            return Err(format!(
                "icons: pending recovery, kept record; {}; retry once clear",
                summary.blocked.join("; ")
            ));
        }
        restored = summary.restored;
    } else {
        let notes = pending_shadow_notes(site);
        if !notes.is_empty() {
            return Ok(format_pending_no_helper(removed, custom, &notes));
        }
    }
    fs::remove_file(&record_path.anchored)
        .map_err(|e| icon_err(&record_path.shown, "removed", &e))?;
    pending.clear()?;
    if removed == 0 && custom == 0 && restored > 0 {
        return Ok("icons: restored standalone icons".to_string());
    }
    Ok(format_release_ok(removed, custom, helper_ran))
}

pub(super) fn release_without_record(
    site: &Site,
    lock: &File,
    pending: &StatePath,
    deadline: Instant,
) -> Result<String, String> {
    let helper_ran = if has_stashed_icons(&site.state_dir) && has_any_omarchy_icon_symlink(site) {
        guard_dangling_foreign_redraw(site)?;
        run_helper_before(&site.program, &site.omarchy_root, helper_deadline(deadline))?.is_some()
    } else {
        true
    };
    if !helper_ran {
        let notes = pending_shadow_notes(site);
        if !notes.is_empty() {
            return Ok(format!(
                "icons: pending icon restore ({}; {HELPER} is not installed)",
                notes.join("; ")
            ));
        }
    }
    let summary = restore_standalone_shadows(site, lock, deadline)?;
    check_restore_blocked(&summary)?;
    pending.clear()?;
    Ok(if summary.restored > 0 {
        "icons: restored standalone icons".to_string()
    } else {
        NO_RECORD.to_string()
    })
}

pub(super) struct RestoreSummary {
    pub(super) restored: usize,
    pub(super) blocked: Vec<String>,
}

pub(super) enum SlotRestore {
    Restored(String),
    Retired,
    Blocked(String),
    Mismatch(String),
}

pub(super) fn restore_missing_from_stash(
    site: &Site,
    stash_dir: &StatePath,
    manifest: &ManifestState,
    name: &str,
    rel: &str,
    embedded: &[u8],
) -> Result<SlotRestore, String> {
    let target = site.data_home.join(rel);
    let stash = stash_dir.anchored.join(name);
    let stash_shown = stash_dir.shown.join(name);
    let manifest_shown = site.data_home.join(MANIFEST_REL);
    match manifest {
        ManifestState::Unreadable => Ok(SlotRestore::Blocked(format!(
            "{} (manifest {} is unreadable; kept backup in {})",
            shown_path(&target),
            shown_path(&manifest_shown),
            shown_path(&stash_shown)
        ))),
        ManifestState::Missing => {
            let _ = fs::remove_file(&stash);
            Ok(SlotRestore::Retired)
        }
        ManifestState::Present(map) => {
            let Some(expected) = map.get(name) else {
                let _ = fs::remove_file(&stash);
                return Ok(SlotRestore::Retired);
            };
            let Some(stashed) = read_regular_capped(&stash) else {
                return Ok(SlotRestore::Blocked(format!(
                    "{} (unreadable backup {})",
                    shown_path(&target),
                    shown_path(&stash_shown)
                )));
            };
            let bytes = if template_hash(&stashed) == *expected {
                stashed.as_slice()
            } else if template_hash(embedded) == *expected {
                embedded
            } else {
                return Ok(SlotRestore::Mismatch(format!(
                    "{name} (manifest digest {expected} matches neither backup nor embedded icon)"
                )));
            };
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| icon_err(parent, "created", &e))?;
            }
            if write_new(&target, bytes)? {
                let _ = fs::remove_file(&stash);
                Ok(SlotRestore::Restored(expected.clone()))
            } else {
                Ok(SlotRestore::Blocked(format!(
                    "{} is occupied; kept backup in {}",
                    shown_path(&target),
                    shown_path(&stash_shown)
                )))
            }
        }
    }
}

pub(super) fn check_restore_blocked(summary: &RestoreSummary) -> Result<(), String> {
    if summary.blocked.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "icons: pending recovery; {}; retry once clear",
            summary.blocked.join("; ")
        ))
    }
}

pub(super) fn restore_standalone_shadows(
    site: &Site,
    lock: &File,
    deadline: Instant,
) -> Result<RestoreSummary, String> {
    let stash_dir = state_file(lock, &site.state_dir, SHADOW_DIR);
    if !check_existing_dir(&stash_dir.anchored)? {
        return Ok(RestoreSummary {
            restored: 0,
            blocked: Vec::new(),
        });
    }
    let _data_lock = lock_data_dir_before(&site.data_home, deadline, lock)?;
    let manifest = read_manifest_icon_digests(&site.data_home);
    let (mut restored, mut blocked, mut mismatched) = (0usize, Vec::new(), Vec::new());
    for (name, rel, embedded) in HICOLOR_ICONS {
        let stash = stash_dir.anchored.join(name);
        if matches!(fs::symlink_metadata(&stash), Err(e) if e.kind() == ErrorKind::NotFound) {
            continue;
        }
        let stash_shown = stash_dir.shown.join(name);
        let target = site.data_home.join(rel);
        match fs::symlink_metadata(&target) {
            Ok(_) => {
                if matching_manifest_regular(&manifest, name, &target).is_some() {
                    let _ = fs::remove_file(&stash);
                } else if is_omarchy_icon_symlink(&target, &site.omarchy_icons_dir.join(name)) {
                    blocked.push(format!(
                        "{} still links to Omarchy; kept backup in {}",
                        shown_path(&target),
                        shown_path(&stash_shown)
                    ));
                } else {
                    blocked.push(format!(
                        "{} is occupied; kept backup in {}",
                        shown_path(&target),
                        shown_path(&stash_shown)
                    ));
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                match restore_missing_from_stash(site, &stash_dir, &manifest, name, rel, embedded)?
                {
                    SlotRestore::Restored(_) => restored += 1,
                    SlotRestore::Retired => {}
                    SlotRestore::Blocked(msg) => blocked.push(msg),
                    SlotRestore::Mismatch(msg) => mismatched.push(msg),
                }
            }
            Err(e) => return Err(icon_err(&target, "inspected", &e)),
        }
    }
    let _ = fs::remove_dir(&stash_dir.anchored);
    if !mismatched.is_empty() {
        return Err(format_mismatch_err(&stash_dir.shown, &mismatched));
    }
    Ok(RestoreSummary { restored, blocked })
}
