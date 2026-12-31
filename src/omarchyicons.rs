// Manage Omarchy 4.6 user icon overlay templates under ~/.config/omarchy/icons for flea --default and flea --icons.
use crate::userfile::{env_dir, home, state_home};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[path = "omarchyicons_plan.rs"]
mod plan;
#[path = "omarchyicons_state.rs"]
mod state;
#[path = "omarchyicons_store.rs"]
mod store;
#[path = "omarchyicons_templates.rs"]
mod templates;

use plan::{
    apply_claim_writes, build_claim_plans, plan_release_item, recover_record, rollback_claim,
    write_intent, Applied, ClaimPlan, ReleasePlan,
};
use state::{active_set, inside_home, opted_out, OPT_OUT, OPT_OUT_TEXT, PENDING};
use store::{
    check_existing_dir, combine_rollback, ensure_reversible_window, helper_deadline, icon_err,
    lock_state, lock_state_if_present, program_exists, prune_empty_dirs, read_intent, read_record,
    rollback_release, run_helper_before, split_rel, state_file, store_intent, store_record,
    StatePath, ICONS_DEFAULT_BUDGET,
};
#[cfg(test)]
use store::run_helper;
use templates::{change_owned, OwnedChange};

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

const OTHER_SET: &str = "icons: skipped, the current icon set is not Papercraft or Arcade";
const FOREIGN_STATE: &str = "icons: skipped, XDG_STATE_HOME is outside this home";
const OPTED_OUT: &str = "icons: off, run flea --icons to turn them on";
const UP_TO_DATE: &str = "icons: up to date";
const OMARCHY_SHIPS: &str = "icons: left alone, Omarchy ships Flea's icons";

// Explicit runs for flea --default and flea --icons; Sync runs behind a window and never undoes a user's choice.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Explicit,
    Sync,
}

// Every path one run reads or writes, so a test can name its own.
struct Site {
    program: PathBuf,
    omarchy_root: PathBuf,
    user_root: PathBuf,
    state_dir: PathBuf,
    set_name: PathBuf,
}

impl Site {
    fn user() -> Result<Self, String> {
        let home = home()?;
        Ok(Self {
            program: PathBuf::from(HELPER),
            omarchy_root: omarchy_root(),
            user_root: home.join(".config/omarchy/icons"),
            state_dir: state_home()?.join("flea"),
            set_name: home.join(".local/state/omarchy/current/icons.name"),
        })
    }

    fn built_in_sets(&self) -> Vec<&'static str> {
        let icons = self.omarchy_root.join("icons");
        SETS.into_iter()
            .filter(|set| icons.join(set).is_dir())
            .collect()
    }
}

pub(crate) fn claim() -> Result<String, String> { claim_before(Instant::now() + ICONS_DEFAULT_BUDGET) }

pub(crate) fn claim_before(deadline: Instant) -> Result<String, String> {
    match Site::user() {
        Ok(site) => claim_with_before(&site, Mode::Explicit, deadline),
        Err(_) if !program_exists(Path::new(HELPER)) => Ok(SKIPPED.to_string()),
        Err(error) => Err(error),
    }
}

pub(crate) fn release() -> Result<String, String> { release_before(Instant::now() + ICONS_DEFAULT_BUDGET) }
pub(crate) fn release_before(deadline: Instant) -> Result<String, String> { release_with_before(&Site::user()?, deadline) }
pub(crate) fn sync() -> Result<String, String> { sync_in_home(&Site::user()?, &home()?) }

fn sync_in_home(site: &Site, home: &Path) -> Result<String, String> {
    // A sandboxed run keeps its record elsewhere, so templates it wrote here would lose their owner.
    if !inside_home(home, &site.state_dir) {
        return Ok(FOREIGN_STATE.to_string());
    }
    sync_if_needed(site)
}

fn omarchy_root() -> PathBuf {
    env_dir("OMARCHY_PATH").unwrap_or_else(|| PathBuf::from("/usr/share/omarchy"))
}

// Every check before the lock only reads, so an ordinary launch writes nothing and starts no helper.
fn sync_if_needed(site: &Site) -> Result<String, String> {
    if !program_exists(&site.program) {
        return Ok(SKIPPED.to_string());
    }
    let sets = site.built_in_sets();
    if !active_set(&site.set_name).is_some_and(|set| sets.contains(&&*set)) {
        return Ok(OTHER_SET.to_string());
    }
    if opted_out(&site.state_dir) {
        return Ok(OPTED_OUT.to_string());
    }
    // A state Flea cannot read is not settled, so the locked run below reports it.
    if settled(site, &sets).unwrap_or(false) {
        return Ok(UP_TO_DATE.to_string());
    }
    claim_with_before(site, Mode::Sync, Instant::now() + ICONS_DEFAULT_BUDGET)
}

// No cut-off run to finish and nothing to write, read without the icon lock.
fn settled(site: &Site, sets: &[&str]) -> Result<bool, String> {
    check_existing_dir(&site.state_dir)?;
    if StatePath::unlocked(&site.state_dir, PENDING).exists() {
        return Ok(false);
    }
    let recorded = read_record(&StatePath::unlocked(&site.state_dir, RECORD))?.unwrap_or_default();
    let plans = build_claim_plans(site, sets, &recorded, &BTreeMap::new(), Mode::Sync)?;
    Ok(plans.iter().all(|plan| plan.settled(&recorded)))
}

#[cfg(test)]
fn claim_with(site: &Site, mode: Mode) -> Result<String, String> { claim_with_before(site, mode, Instant::now() + ICONS_DEFAULT_BUDGET) }

fn claim_with_before(site: &Site, mode: Mode, deadline: Instant) -> Result<String, String> {
    let explicit = mode == Mode::Explicit;
    let sets = site.built_in_sets();
    let skipped = if !program_exists(&site.program) {
        Some(SKIPPED)
    } else {
        sets.is_empty().then_some(NO_SETS)
    };
    if let Some(line) = skipped {
        // Asking for the icons still ends an opt-out, so a later Omarchy update can bring them.
        if explicit
            && opted_out(&site.state_dir)
            && let Some(lock) = lock_state_if_present(&site.state_dir, deadline)?
        {
            state_file(&lock, &site.state_dir, OPT_OUT).clear()?;
        }
        return Ok(line.to_string());
    }
    let lock = lock_state(&site.state_dir, deadline)?;
    let opt_out = state_file(&lock, &site.state_dir, OPT_OUT);
    if explicit {
        opt_out.clear()?;
    } else if opt_out.exists() {
        // An off that took the lock first wins over a launch that was already waiting.
        return Ok(OPTED_OUT.to_string());
    }
    let pending = state_file(&lock, &site.state_dir, PENDING);
    let interrupted = pending.exists();
    let intent = read_intent(&pending);
    let record_path = state_file(&lock, &site.state_dir, RECORD);
    let previous = recover_record(&record_path, &site.user_root, &intent)?;
    let recorded = previous.clone().unwrap_or_default();
    let plans = build_claim_plans(site, &sets, &recorded, &intent, mode)?;
    if !explicit && !interrupted && plans.iter().all(|plan| plan.settled(&recorded)) {
        return Ok(UP_TO_DATE.to_string());
    }
    let mut next_record = recorded.clone();
    // A sync keeps the entry of a template the user edited or deleted, which is how it stays theirs.
    if explicit {
        next_record.retain(|rel, _| split_rel(rel).is_some_and(|(set, _)| !sets.contains(&set)));
    }
    #[cfg(test)]
    tests::run_before_apply();
    let has_writes = plans.iter().any(ClaimPlan::writes);
    if has_writes || interrupted || (next_record != recorded && !next_record.is_empty()) {
        ensure_reversible_window(deadline)?;
    }
    if has_writes {
        store_intent(&pending, &write_intent(&plans), interrupted)?;
    }
    let mut applied = Applied::default();
    let outcome = apply_claim_writes(&site.user_root, plans, &mut next_record, &mut applied)
        .and_then(|custom| {
            let drew = applied.changed() || interrupted;
            if next_record != recorded {
                store_record(&record_path, &next_record, previous.is_some())?;
            }
            // An unchanged record, or one that just emptied with no file touched, leaves nothing to redraw.
            if drew || (next_record != recorded && !next_record.is_empty()) {
                run_helper_before(&site.program, &site.omarchy_root, helper_deadline(deadline))?
                    .ok_or_else(|| SKIPPED.to_string())?;
            }
            Ok(custom)
        });
    let custom = match outcome {
        Ok(custom) => custom,
        Err(err) => {
            let mut undone = rollback_claim(&applied, &record_path, previous.as_ref());
            if undone.is_ok() && !interrupted {
                undone = pending.clear();
            }
            return Err(combine_rollback(err, undone));
        }
    };
    pending.clear()?;
    if applied.retired() > 0 {
        prune_empty_dirs(&site.user_root, &sets);
    }
    Ok(format_claim(&applied, &recorded, &next_record, custom))
}

#[cfg(test)]
fn release_with(site: &Site) -> Result<String, String> { release_with_before(site, Instant::now() + ICONS_DEFAULT_BUDGET) }

fn release_with_before(site: &Site, deadline: Instant) -> Result<String, String> {
    let (user_root, state_dir) = (&site.user_root, &site.state_dir);
    let lock = lock_state(state_dir, deadline)?;
    // First, so an off that cannot finish still stops the next window from installing them again.
    state_file(&lock, state_dir, OPT_OUT).mark(OPT_OUT_TEXT)?;
    let pending = state_file(&lock, state_dir, PENDING);
    let record_path = state_file(&lock, state_dir, RECORD);
    let Some(recorded) = recover_record(&record_path, user_root, &read_intent(&pending))? else {
        pending.clear()?;
        return Ok(NO_RECORD.to_string());
    };
    let mut actions = Vec::new();
    let mut sets_touched: Vec<&str> = Vec::new();
    for (rel, want_hash) in &recorded {
        let Some((set, _)) = split_rel(rel) else {
            return Err(format!(
                "icons: invalid entry {rel} in {}",
                crate::claims::shown_path(&record_path.shown)
            ));
        };
        if !sets_touched.contains(&set) {
            sets_touched.push(set);
        }
        actions.push(plan_release_item(user_root, set, rel, want_hash)?);
    }
    #[cfg(test)]
    tests::run_before_apply();
    if actions
        .iter()
        .any(|a| matches!(a, ReleasePlan::Remove(..) | ReleasePlan::Missing))
    {
        ensure_reversible_window(deadline)?;
    }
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
        match run_helper_before(&site.program, &site.omarchy_root, helper_deadline(deadline)) {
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
    pending.clear()?;
    Ok(format_release_ok(removed.len(), custom_n, helper_ran))
}

fn format_claim(
    applied: &Applied,
    recorded: &BTreeMap<String, String>,
    record: &BTreeMap<String, String>,
    custom: usize,
) -> String {
    let (owned, retired) = (record.len(), applied.retired());
    let left = format!("{custom} user template{}", plural(custom));
    let gone = format!(
        "removed {retired} template{} another Flea icon replaces",
        plural(retired)
    );
    if record.is_empty() {
        return match (retired, custom) {
            (0, 0) => OMARCHY_SHIPS.to_string(),
            (0, _) => format!("icons: left alone, {left} already present"),
            _ => format!("icons: {gone}"),
        };
    }
    let mut line = if !applied.changed() && record == recorded {
        ALREADY_INSTALLED.to_string()
    } else {
        let sets: Vec<&str> = SETS
            .into_iter()
            .filter(|set| record.keys().any(|rel| rel.starts_with(&format!("{set}/"))))
            .collect();
        let verb = if applied.written() > 0 {
            "installed"
        } else {
            "synced"
        };
        format!(
            "icons: {verb} {owned} template{} ({})",
            plural(owned),
            sets.join(", ")
        )
    };
    if retired > 0 {
        line.push_str(&format!(", {gone}"));
    }
    if custom > 0 {
        line.push_str(&format!(", left {left} alone"));
    }
    line
}

fn format_release_ok(removed: usize, custom: usize, helper_ran: bool) -> String {
    let suffix = if helper_ran { "" } else { " (omarchy-theme-set-icons is not installed)" };
    match (removed, custom) {
        (0, 0) => format!("icons: cleared record, templates were already absent{suffix}"),
        (0, c) => format!("icons: left {c} user-modified template{} alone{suffix}", plural(c)),
        (r, 0) => format!("icons: removed {r} template{}{suffix}", plural(r)),
        (r, c) => format!("icons: removed {r} template{}, left {c} user-modified template{} alone{suffix}", plural(r), plural(c)),
    }
}

fn plural(n: usize) -> &'static str { if n == 1 { "" } else { "s" } }

#[cfg(test)]
#[path = "omarchyicons_tests.rs"]
mod tests;
