// Manage Omarchy 4.6 user icon overlay templates under ~/.config/omarchy/icons for flea --default.
use crate::userfile::{env_dir, home, state_home};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "omarchyicons_store.rs"]
mod store;

#[path = "omarchyicons_templates.rs"]
mod templates;

use store::{
    apply_claim_writes, check_existing_dir, combine_rollback, icon_err, lock_state,
    lock_state_if_present, program_exists, prune_empty_dirs, read_record, rollback_claim,
    rollback_release, run_helper, split_rel, state_record, store_record, ClaimPlan,
};
use templates::{change_owned, inspect_regular_hash, template_hash, OwnedChange, TemplateHash};

const SETS: [&str; 2] = ["papercraft", "arcade"];
const ICON_FILE: &str = "com.thisisgm.flea.svg.tpl";
const LOGO_FILE: &str = "com.thisisgm.flea-logo.svg.tpl";
const TEMPLATES: [(&str, &str, &str); 4] = [
    (
        "papercraft",
        ICON_FILE,
        include_str!("../packaging/omarchy-icons/papercraft/com.thisisgm.flea.svg.tpl"),
    ),
    (
        "papercraft",
        LOGO_FILE,
        include_str!("../packaging/omarchy-icons/papercraft/com.thisisgm.flea-logo.svg.tpl"),
    ),
    (
        "arcade",
        ICON_FILE,
        include_str!("../packaging/omarchy-icons/arcade/com.thisisgm.flea.svg.tpl"),
    ),
    (
        "arcade",
        LOGO_FILE,
        include_str!("../packaging/omarchy-icons/arcade/com.thisisgm.flea-logo.svg.tpl"),
    ),
];
const HELPER: &str = "omarchy-theme-set-icons";
const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
const RECORD: &str = "default-icons.txt";
const RECORD_MAX: u64 = 4096;
const FILE_MAX: u64 = 64 * 1024;
const FILE_MODE: u32 = 0o644;
const SKIPPED: &str = "icons: skipped, omarchy-theme-set-icons is not installed";
const NO_SETS: &str = "icons: skipped, no built-in Omarchy icon sets found";
const ALREADY_INSTALLED: &str = "icons: already installed";
const NO_RECORD: &str = "icons: nothing to undo, no flea --default icon record";

pub(super) fn claim() -> Result<String, String> {
    claim_with(
        Path::new(HELPER),
        &omarchy_root(),
        || Ok(home()?.join(".config/omarchy/icons")),
        record_dir,
    )
}

pub(super) fn release() -> Result<String, String> {
    release_with(
        Path::new(HELPER),
        &omarchy_root(),
        &home()?.join(".config/omarchy/icons"),
        &record_dir()?,
    )
}

fn omarchy_root() -> PathBuf {
    env_dir("OMARCHY_PATH").unwrap_or_else(|| PathBuf::from("/usr/share/omarchy"))
}

fn record_dir() -> Result<PathBuf, String> {
    Ok(state_home()?.join("flea"))
}

enum ReleasePlan {
    Remove(PathBuf, String),
    Missing,
    KeepCustom,
}

fn claim_with(
    program: &Path,
    omarchy_root: &Path,
    user_icons: impl FnOnce() -> Result<PathBuf, String>,
    record_dir: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<String, String> {
    if !program_exists(program) {
        return Ok(SKIPPED.to_string());
    }
    let system_icons = omarchy_root.join("icons");
    let active_sets: Vec<&str> = SETS
        .into_iter()
        .filter(|set| system_icons.join(set).is_dir())
        .collect();
    if active_sets.is_empty() {
        return Ok(NO_SETS.to_string());
    }
    let user_root = user_icons()?;
    let state_dir = record_dir()?;
    let lock = lock_state(&state_dir)?;
    let record_path = state_record(&lock, &state_dir);
    let previous = read_record(&record_path)?;
    let empty_record = BTreeMap::new();
    let prev_map = previous.as_ref().unwrap_or(&empty_record);
    check_existing_dir(&user_root)?;
    for set in &active_sets {
        check_existing_dir(&user_root.join(set))?;
    }
    let plans = build_claim_plans(&user_root, &active_sets, prev_map)?;
    let mut next_record = prev_map.clone();
    next_record.retain(|rel, _| split_rel(rel).is_some_and(|(set, _)| !active_sets.contains(&set)));
    #[cfg(test)]
    tests::run_before_apply();
    let mut created_dirs = Vec::new();
    let mut applied = Vec::new();
    let custom_n = match apply_claim_writes(
        &user_root,
        plans,
        &mut next_record,
        &mut created_dirs,
        &mut applied,
    ) {
        Ok(custom_n) => custom_n,
        Err(err) => {
            let rb = rollback_claim(&applied, &created_dirs, &record_path, previous.as_ref());
            return Err(combine_rollback(err, rb));
        }
    };
    if previous.is_some() && applied.is_empty() && next_record == *prev_map {
        return Ok(if custom_n == 0 {
            ALREADY_INSTALLED.to_string()
        } else {
            format!(
                "icons: already installed, left {} user template{} alone",
                custom_n,
                plural(custom_n)
            )
        });
    }
    if next_record.is_empty() {
        if previous.is_some() {
            fs::remove_file(&record_path.anchored)
                .map_err(|e| icon_err(&record_path.shown, "removed", &e))?;
        }
        return Ok(format!(
            "icons: left alone, {} user template{} already present",
            custom_n,
            plural(custom_n)
        ));
    }
    if let Err(err) = store_record(&record_path, &next_record, previous.is_some()) {
        let rb = rollback_claim(&applied, &created_dirs, &record_path, previous.as_ref());
        return Err(combine_rollback(err, rb));
    }
    let owned_sets: Vec<&str> = SETS
        .into_iter()
        .filter(|set| {
            next_record
                .keys()
                .any(|rel| rel.starts_with(&format!("{set}/")))
        })
        .collect();
    match run_helper(program, omarchy_root) {
        Ok(Some(())) => Ok(format_claim_ok(
            applied.len(),
            next_record.len(),
            custom_n,
            &owned_sets,
        )),
        Ok(None) => {
            let rb = rollback_claim(&applied, &created_dirs, &record_path, previous.as_ref());
            Err(combine_rollback(SKIPPED.to_string(), rb))
        }
        Err(err) => {
            let rb = rollback_claim(&applied, &created_dirs, &record_path, previous.as_ref());
            Err(combine_rollback(err, rb))
        }
    }
}

fn release_with(
    program: &Path,
    omarchy_root: &Path,
    user_root: &Path,
    state_dir: &Path,
) -> Result<String, String> {
    let lock = match lock_state_if_present(state_dir)? {
        Some(lock) => lock,
        None => return Ok(NO_RECORD.to_string()),
    };
    let record_path = state_record(&lock, state_dir);
    let Some(recorded) = read_record(&record_path)? else {
        return Ok(NO_RECORD.to_string());
    };
    let mut actions = Vec::new();
    let mut sets_touched: Vec<&str> = Vec::new();
    for (rel, want_hash) in &recorded {
        let Some((set, _)) = split_rel(rel) else {
            return Err(format!(
                "icons: invalid entry {rel} in {}",
                record_path.shown.display()
            ));
        };
        if !sets_touched.contains(&set) {
            sets_touched.push(set);
        }
        actions.push(plan_release_item(user_root, set, rel, want_hash)?);
    }
    #[cfg(test)]
    tests::run_before_apply();
    let mut removed = Vec::new();
    let (mut missing_n, mut custom_n) = (0usize, 0usize);
    for action in actions {
        match action {
            ReleasePlan::Remove(path, expected) => match change_owned(&path, &expected, None) {
                Ok(OwnedChange::Applied(bytes)) => removed.push((path, bytes)),
                Ok(OwnedChange::Missing) => missing_n += 1,
                Ok(OwnedChange::Custom) => custom_n += 1,
                Err(err) => {
                    let rb = rollback_release(&removed);
                    return Err(combine_rollback(err, rb));
                }
            },
            ReleasePlan::Missing => missing_n += 1,
            ReleasePlan::KeepCustom => custom_n += 1,
        }
    }
    prune_empty_dirs(user_root, &sets_touched);
    let helper_ran = if !removed.is_empty() || missing_n > 0 {
        match run_helper(program, omarchy_root) {
            Ok(ran) => ran.is_some(),
            Err(err) => {
                let rb = rollback_release(&removed);
                return Err(combine_rollback(err, rb));
            }
        }
    } else {
        true
    };
    fs::remove_file(&record_path.anchored)
        .map_err(|e| icon_err(&record_path.shown, "removed", &e))?;
    Ok(format_release_ok(removed.len(), custom_n, helper_ran))
}

fn build_claim_plans(
    user_root: &Path,
    active_sets: &[&str],
    previous: &BTreeMap<String, String>,
) -> Result<Vec<ClaimPlan>, String> {
    let mut plans = Vec::new();
    for (set, file, body) in TEMPLATES {
        if !active_sets.contains(&set) {
            continue;
        }
        let rel = format!("{set}/{file}");
        let dest = user_root.join(&rel);
        let want_hash = template_hash(body.as_bytes());
        let plan = match inspect_regular_hash(&dest)? {
            TemplateHash::Missing => ClaimPlan::Create(rel, body.as_bytes(), want_hash),
            TemplateHash::Regular(actual) if actual == want_hash => ClaimPlan::Same(rel, want_hash),
            TemplateHash::Regular(actual) if previous.get(&rel) == Some(&actual) => {
                ClaimPlan::Update(rel, body.as_bytes(), want_hash, actual)
            }
            _ => ClaimPlan::KeepCustom,
        };
        plans.push(plan);
    }
    Ok(plans)
}

fn plan_release_item(
    user_root: &Path,
    set: &str,
    rel: &str,
    want_hash: &str,
) -> Result<ReleasePlan, String> {
    if !check_existing_dir(user_root)? || !check_existing_dir(&user_root.join(set))? {
        return Ok(ReleasePlan::Missing);
    }
    let dest = user_root.join(rel);
    match inspect_regular_hash(&dest)? {
        TemplateHash::Missing => Ok(ReleasePlan::Missing),
        TemplateHash::Regular(actual) if actual == want_hash => {
            Ok(ReleasePlan::Remove(dest, actual))
        }
        _ => Ok(ReleasePlan::KeepCustom),
    }
}

fn format_claim_ok(written: usize, owned: usize, custom: usize, sets: &[&str]) -> String {
    let verb = if written > 0 { "installed" } else { "synced" };
    let base = format!(
        "icons: {verb} {owned} template{} ({})",
        plural(owned),
        sets.join(", ")
    );
    if custom == 0 {
        base
    } else {
        format!(
            "{base}, left {custom} user template{} alone",
            plural(custom)
        )
    }
}

fn format_release_ok(removed: usize, custom: usize, helper_ran: bool) -> String {
    let suffix = if helper_ran {
        ""
    } else {
        " (omarchy-theme-set-icons is not installed)"
    };
    match (removed, custom) {
        (0, 0) => format!("icons: cleared record, templates were already absent{suffix}"),
        (0, c) => format!(
            "icons: left {c} user-modified template{} alone{suffix}",
            plural(c)
        ),
        (r, 0) => format!("icons: removed {r} template{}{suffix}", plural(r)),
        (r, c) => format!(
            "icons: removed {r} template{}, left {c} user-modified template{} alone{suffix}",
            plural(r),
            plural(c)
        ),
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

#[cfg(test)]
#[path = "omarchyicons_tests.rs"]
mod tests;
