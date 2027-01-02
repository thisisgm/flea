// Manage Omarchy 4.6 user icon overlay templates under ~/.config/omarchy/icons for flea --default and flea --icons.
use crate::userfile::{data_home, env_dir, home, state_home};
use std::collections::BTreeMap;
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[path = "omarchyicons_plan.rs"]
mod plan;
#[path = "omarchyicons_shadow.rs"]
mod shadow;
#[path = "omarchyicons_shadow_guard.rs"]
mod shadow_guard;
#[path = "omarchyicons_shadow_state.rs"]
mod shadow_state;
#[path = "omarchyicons_state.rs"]
mod state;
#[path = "omarchyicons_store.rs"]
mod store;
#[path = "omarchyicons_templates.rs"]
mod templates;

use plan::{
    apply_claim_writes, build_claim_plans, plan_release, recover_record, rollback_claim,
    write_intent, Applied, ClaimPlan, ReleasePlan,
};
use shadow::{
    clear_standalone_shadows, combine_shadow_rollback, finish_claim_shadows, has_shadow_work,
    missing_stashed_mask, restore_if_stashed, restore_locked_stashes, ClearedShadows,
};
use shadow_guard::{finish_release_shadows, guard_dangling_foreign_redraw, release_without_record};
use shadow_state::{has_any_omarchy_icon_symlink, UNRENDERED};
use state::{active_set, format_claim, inside_home, opted_out, OPT_OUT, OPT_OUT_TEXT, PENDING};
#[cfg(test)]
use store::run_helper;
use store::{
    check_existing_dir, combine_rollback, ensure_reversible_window, helper_deadline, lock_state,
    lock_state_if_present, program_exists, prune_empty_dirs, read_intent, read_record,
    rollback_release, run_helper_before, split_rel, state_file, store_intent, store_record,
    StatePath, ICONS_DEFAULT_BUDGET,
};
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
    data_home: PathBuf,
    set_name: PathBuf,
    omarchy_icons_dir: PathBuf,
}

impl Site {
    fn user() -> Result<Self, String> {
        let home = home()?;
        Ok(Self {
            program: PathBuf::from(HELPER),
            omarchy_root: omarchy_root(),
            user_root: home.join(".config/omarchy/icons"),
            state_dir: state_home()?.join("flea"),
            data_home: data_home()?,
            set_name: home.join(".local/state/omarchy/current/icons.name"),
            omarchy_icons_dir: home.join(".local/state/omarchy/current/icons"),
        })
    }

    fn built_in_sets(&self) -> Vec<&'static str> {
        let icons = self.omarchy_root.join("icons");
        SETS.into_iter()
            .filter(|set| icons.join(set).is_dir())
            .collect()
    }
}

pub(crate) fn claim() -> Result<String, String> {
    claim_before(Instant::now() + ICONS_DEFAULT_BUDGET)
}

pub(crate) fn claim_before(deadline: Instant) -> Result<String, String> {
    match Site::user() {
        Ok(site) => claim_with_before(&site, Mode::Explicit, deadline),
        Err(_) if !program_exists(Path::new(HELPER)) => Ok(SKIPPED.to_string()),
        Err(error) => Err(error),
    }
}

pub(crate) fn release() -> Result<String, String> {
    release_before(Instant::now() + ICONS_DEFAULT_BUDGET)
}
pub(crate) fn release_before(deadline: Instant) -> Result<String, String> {
    release_with_before(&Site::user()?, deadline)
}
pub(crate) fn sync() -> Result<String, String> {
    sync_in_home(&Site::user()?, &home()?)
}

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
    let Some(current_set) = active_set(&site.set_name).filter(|set| sets.contains(&&**set)) else {
        restore_if_stashed(site, Instant::now() + ICONS_DEFAULT_BUDGET)?;
        return Ok(OTHER_SET.to_string());
    };
    if opted_out(&site.state_dir) {
        restore_if_stashed(site, Instant::now() + ICONS_DEFAULT_BUDGET)?;
        return Ok(OPTED_OUT.to_string());
    }
    // A state Flea cannot read is not settled, so the locked run below reports it.
    if settled(site, &sets, &current_set).unwrap_or(false) {
        return Ok(UP_TO_DATE.to_string());
    }
    claim_with_before(site, Mode::Sync, Instant::now() + ICONS_DEFAULT_BUDGET)
}

// No cut-off run to finish and nothing to write, read without the icon lock.
fn settled(site: &Site, sets: &[&str], active_set: &str) -> Result<bool, String> {
    check_existing_dir(&site.state_dir)?;
    if StatePath::unlocked(&site.state_dir, PENDING).exists() || has_shadow_work(site, active_set) {
        return Ok(false);
    }
    let recorded = read_record(&StatePath::unlocked(&site.state_dir, RECORD))?.unwrap_or_default();
    let plans = build_claim_plans(site, sets, &recorded, &BTreeMap::new(), Mode::Sync)?;
    Ok(plans.iter().all(|plan| plan.settled(&recorded)))
}

#[cfg(test)]
fn claim_with(site: &Site, mode: Mode) -> Result<String, String> {
    claim_with_before(site, mode, Instant::now() + ICONS_DEFAULT_BUDGET)
}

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
        restore_locked_stashes(site, &lock, deadline)?;
        return Ok(OPTED_OUT.to_string());
    }
    let pending = state_file(&lock, &site.state_dir, PENDING);
    let interrupted = pending.exists();
    let intent = read_intent(&pending);
    let record_path = state_file(&lock, &site.state_dir, RECORD);
    let previous = recover_record(&record_path, &site.user_root, &intent)?;
    let recorded = previous.clone().unwrap_or_default();
    let active_builtin = active_set(&site.set_name).filter(|set| sets.contains(&&**set));
    let shadow_work = active_builtin
        .as_deref()
        .is_some_and(|set| has_shadow_work(site, set));
    let missing_before = missing_stashed_mask(site);
    let has_missing_stashed = active_builtin.is_some() && missing_before.into_iter().any(|m| m);
    let plans = build_claim_plans(site, &sets, &recorded, &intent, mode)?;
    if !explicit && !interrupted && !shadow_work && plans.iter().all(|p| p.settled(&recorded)) {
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
    if has_writes
        || interrupted
        || shadow_work
        || (next_record != recorded && !next_record.is_empty())
    {
        ensure_reversible_window(deadline)?;
    }
    if has_writes {
        store_intent(&pending, &write_intent(&plans), interrupted)?;
    }
    let mut applied = Applied::default();
    let mut cleared = ClearedShadows::default();
    let outcome = apply_claim_writes(&site.user_root, plans, &mut next_record, &mut applied)
        .and_then(|custom| {
            let has_new_work = applied.changed()
                || interrupted
                || (explicit && has_missing_stashed)
                || (next_record != recorded && !next_record.is_empty());
            if let Some(ref set) = active_builtin {
                clear_standalone_shadows(
                    site,
                    &lock,
                    (!has_writes && !interrupted).then_some(&pending),
                    deadline,
                    set,
                    explicit && has_new_work,
                    &mut cleared,
                )?;
            }
            let needs_redraw = has_new_work || cleared.changed();
            if needs_redraw {
                guard_dangling_foreign_redraw(site)?;
            }
            if next_record != recorded {
                store_record(&record_path, &next_record, previous.is_some())?;
            }
            // An unchanged record, or one that just emptied with no file touched, leaves nothing to redraw.
            if needs_redraw {
                run_helper_before(&site.program, &site.omarchy_root, helper_deadline(deadline))?
                    .ok_or_else(|| SKIPPED.to_string())?;
            }
            Ok(custom)
        });
    let custom = match outcome {
        Ok(custom) => custom,
        Err(err) => {
            let mut undone = combine_shadow_rollback(
                rollback_claim(&applied, &record_path, previous.as_ref()),
                &cleared,
                site,
            );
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
    let shadow = finish_claim_shadows(
        site,
        &lock,
        deadline,
        active_builtin.as_deref(),
        &mut cleared,
        missing_before,
    )?;
    Ok(format_claim(
        &applied,
        &recorded,
        &next_record,
        custom,
        shadow,
    ))
}

#[cfg(test)]
fn release_with(site: &Site) -> Result<String, String> {
    release_with_before(site, Instant::now() + ICONS_DEFAULT_BUDGET)
}

fn release_with_before(site: &Site, deadline: Instant) -> Result<String, String> {
    let (user_root, state_dir) = (&site.user_root, &site.state_dir);
    let lock = lock_state(state_dir, deadline)?;
    // First, so an off that cannot finish still stops the next window from installing them again.
    state_file(&lock, state_dir, OPT_OUT).mark(OPT_OUT_TEXT)?;
    state_file(&lock, state_dir, UNRENDERED).clear()?;
    let pending = state_file(&lock, state_dir, PENDING);
    let record_path = state_file(&lock, state_dir, RECORD);
    let Some(recorded) = recover_record(&record_path, user_root, &read_intent(&pending))? else {
        return release_without_record(site, &lock, &pending, deadline);
    };
    let (actions, sets_touched) = plan_release(&recorded, user_root, &record_path.shown)?;
    #[cfg(test)]
    tests::run_before_apply();
    let has_omarchy_link = has_any_omarchy_icon_symlink(site);
    if actions.iter().any(|a| matches!(a, ReleasePlan::Remove(..))) || has_omarchy_link {
        ensure_reversible_window(deadline)?;
    }
    let mut removed = Vec::new();
    let mut custom_n = 0usize;
    for action in actions {
        match action {
            ReleasePlan::Remove(path, expected) => match change_owned(&path, &expected, None) {
                Ok(OwnedChange::Applied(bytes)) => removed.push((path, bytes)),
                Ok(OwnedChange::Missing) => {}
                Ok(OwnedChange::Custom) => custom_n += 1,
                Err(err) => {
                    let rb = rollback_release(&removed);
                    return Err(combine_rollback(err, rb));
                }
            },
            ReleasePlan::Missing => {}
            ReleasePlan::KeepCustom => custom_n += 1,
        }
    }
    prune_empty_dirs(user_root, &sets_touched);
    let helper_ran = if !removed.is_empty() || has_omarchy_link {
        if let Err(err) = guard_dangling_foreign_redraw(site) {
            let rb = rollback_release(&removed);
            return Err(combine_rollback(err, rb));
        }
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
    finish_release_shadows(
        site,
        &lock,
        &record_path,
        &pending,
        deadline,
        removed.len(),
        custom_n,
        helper_ran,
    )
}

#[cfg(test)]
#[path = "omarchyicons_tests.rs"]
mod tests;
