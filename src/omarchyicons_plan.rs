// What one claim does to each template, the writes themselves and their rollback.
use super::store::{check_existing_dir, icon_err, read_record, split_rel, store_record, StatePath};
use super::templates::{
    change_owned, inspect_regular_hash, template_hash, write_new, OwnedChange, TemplateHash,
};
use super::{Mode, Site, TEMPLATES};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

type Record = BTreeMap<String, String>;

pub(super) enum ClaimPlan {
    Create(String, &'static [u8], String),
    Update(String, &'static [u8], String, String),
    Same(String, String),
    Retire(String, String),
    KeepCustom,
    Leave,
}

impl ClaimPlan {
    pub(super) fn writes(&self) -> bool {
        matches!(self, Self::Create(..) | Self::Update(..) | Self::Retire(..))
    }

    // Nothing to write, and the record already says so.
    pub(super) fn settled(&self, recorded: &Record) -> bool {
        match self {
            Self::Same(rel, hash) => recorded.get(rel) == Some(hash),
            _ => !self.writes(),
        }
    }
}

pub(super) fn build_claim_plans(
    site: &Site,
    active_sets: &[&str],
    recorded: &Record,
    intent: &Record,
    mode: Mode,
) -> Result<Vec<ClaimPlan>, String> {
    check_existing_dir(&site.user_root)?;
    for set in active_sets {
        check_existing_dir(&site.user_root.join(set))?;
    }
    let mut plans = Vec::new();
    for (set, file, body) in TEMPLATES {
        if !active_sets.contains(&set) {
            continue;
        }
        let rel = format!("{set}/{file}");
        let dest = site.user_root.join(&rel);
        let want = template_hash(body.as_bytes());
        let found = match inspect_regular_hash(&dest) {
            // A link or an unreadable file is the user's; one of them never holds back the other templates.
            Err(_) if mode == Mode::Sync => TemplateHash::Custom,
            found => found?,
        };
        let shipped = site.omarchy_root.join("icons").join(&rel);
        let upstream = shipped.is_file() || shipped.with_extension("").is_file();
        // Omarchy draws a user's template over a plain SVG beside it, and os.Stat overwrites a dangling hicolor link.
        let user_svg = dest.with_extension("").symlink_metadata().is_ok()
            || super::shadow_guard::has_dangling_foreign_hicolor_link(site, file);
        let owner = recorded.get(&rel);
        plans.push(match found {
            TemplateHash::Regular(actual) if (upstream || user_svg) && owner == Some(&actual) => {
                ClaimPlan::Retire(rel, actual)
            }
            TemplateHash::Missing if upstream => ClaimPlan::Leave,
            _ if upstream || user_svg => ClaimPlan::KeepCustom,
            // A recorded template that is gone was deleted by the user, unless a cut-off run was replacing it.
            TemplateHash::Missing
                if mode == Mode::Sync
                    && owner.is_some_and(|had| intent.get(&rel).is_none_or(|next| next == had)) =>
            {
                ClaimPlan::Leave
            }
            TemplateHash::Missing => ClaimPlan::Create(rel, body.as_bytes(), want),
            TemplateHash::Regular(actual) if actual == want && owner.is_some() => {
                ClaimPlan::Same(rel, want)
            }
            TemplateHash::Regular(actual) if owner == Some(&actual) => {
                ClaimPlan::Update(rel, body.as_bytes(), want, actual)
            }
            _ => ClaimPlan::KeepCustom,
        });
    }
    Ok(plans)
}

// The hash of every template this run is about to write, stored before the first write.
pub(super) fn write_intent(plans: &[ClaimPlan]) -> Record {
    let written = plans.iter().filter_map(|plan| match plan {
        ClaimPlan::Create(rel, _, hash) | ClaimPlan::Update(rel, _, hash, _) => {
            Some((rel.clone(), hash.clone()))
        }
        _ => None,
    });
    written.collect()
}

// The record, completed with what a cut-off run wrote before it could record it.
// Only a file that still holds the exact bytes that run announced is Flea's; any other stays the user's.
pub(super) fn recover_record(
    record: &StatePath,
    user_root: &Path,
    intent: &Record,
) -> Result<Option<Record>, String> {
    let previous = read_record(record)?;
    let mut owned = previous.clone().unwrap_or_default();
    let mut found = false;
    for (rel, hash) in intent {
        if owned.get(rel) != Some(hash)
            && let Some((set, _)) = split_rel(rel)
            && let Ok(ReleasePlan::Remove(..)) = plan_release_item(user_root, set, rel, hash)
        {
            owned.insert(rel.clone(), hash.clone());
            found = true;
        }
    }
    if !found {
        return Ok(previous);
    }
    // Stored at once, because the next intent replaces the one that proves it.
    store_record(record, &owned, previous.is_some())?;
    Ok(Some(owned))
}

pub(super) enum ReleasePlan {
    Remove(PathBuf, String),
    Missing,
    KeepCustom,
}

pub(super) fn plan_release<'a>(
    recorded: &'a Record,
    user_root: &Path,
    record_shown: &Path,
) -> Result<(Vec<ReleasePlan>, Vec<&'a str>), String> {
    let mut actions = Vec::new();
    let mut sets_touched: Vec<&'a str> = Vec::new();
    for (rel, want_hash) in recorded {
        let Some((set, _)) = split_rel(rel) else {
            return Err(format!(
                "icons: invalid entry {rel} in {}",
                crate::claims::shown_path(record_shown)
            ));
        };
        if !sets_touched.contains(&set) {
            sets_touched.push(set);
        }
        actions.push(plan_release_item(user_root, set, rel, want_hash)?);
    }
    Ok((actions, sets_touched))
}

pub(super) fn plan_release_item(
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

struct WrittenOp {
    path: PathBuf,
    // None is a removed template.
    written: Option<String>,
    old_bytes: Option<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct Applied {
    ops: Vec<WrittenOp>,
    created_dirs: Vec<PathBuf>,
}

impl Applied {
    pub(super) fn changed(&self) -> bool {
        !self.ops.is_empty()
    }

    pub(super) fn written(&self) -> usize {
        self.ops.len() - self.retired()
    }

    pub(super) fn retired(&self) -> usize {
        self.ops.iter().filter(|op| op.written.is_none()).count()
    }

    fn push(&mut self, path: PathBuf, written: Option<String>, old_bytes: Option<Vec<u8>>) {
        self.ops.push(WrittenOp {
            path,
            written,
            old_bytes,
        });
    }

    fn ensure_real_dir(&mut self, dir: &Path) -> Result<(), String> {
        if check_existing_dir(dir)? {
            return Ok(());
        }
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent).map_err(|e| icon_err(parent, "created", &e))?;
        }
        fs::create_dir(dir).map_err(|e| icon_err(dir, "created", &e))?;
        self.created_dirs.push(dir.to_path_buf());
        Ok(())
    }
}

// Returns how many templates were left to the user.
pub(super) fn apply_claim_writes(
    user_root: &Path,
    plans: Vec<ClaimPlan>,
    next_record: &mut Record,
    applied: &mut Applied,
) -> Result<usize, String> {
    let mut custom = 0;
    for plan in plans {
        match plan {
            ClaimPlan::Create(rel, bytes, hash) => {
                let path = user_root.join(&rel);
                applied.ensure_real_dir(user_root)?;
                if let Some(parent) = path.parent() {
                    applied.ensure_real_dir(parent)?;
                }
                if write_new(&path, bytes)? {
                    next_record.insert(rel, hash.clone());
                    applied.push(path, Some(hash), None);
                } else {
                    custom += 1;
                }
            }
            ClaimPlan::Update(rel, bytes, hash, expected) => {
                let path = user_root.join(&rel);
                if let OwnedChange::Applied(old) = change_owned(&path, &expected, Some(bytes))? {
                    next_record.insert(rel, hash.clone());
                    applied.push(path, Some(hash), Some(old));
                } else {
                    custom += 1;
                }
            }
            ClaimPlan::Retire(rel, expected) => {
                let path = user_root.join(&rel);
                match change_owned(&path, &expected, None)? {
                    OwnedChange::Applied(old) => {
                        next_record.remove(&rel);
                        applied.push(path, None, Some(old));
                    }
                    OwnedChange::Missing => {}
                    OwnedChange::Custom => custom += 1,
                }
            }
            ClaimPlan::Same(rel, hash) => {
                if matches!(inspect_regular_hash(&user_root.join(&rel))?, TemplateHash::Regular(actual) if actual == hash)
                {
                    next_record.insert(rel, hash);
                } else {
                    custom += 1;
                }
            }
            ClaimPlan::KeepCustom => custom += 1,
            ClaimPlan::Leave => {}
        }
    }
    #[cfg(test)]
    super::tests::run_after_writes();
    Ok(custom)
}

pub(super) fn rollback_claim(
    applied: &Applied,
    record: &StatePath,
    previous: Option<&Record>,
) -> Result<(), String> {
    // The record goes back first, so a rollback cut off here still finds its files through the intent.
    let restored = match previous {
        Some(previous) => store_record(record, previous, record.exists()),
        None => record.clear(),
    };
    let mut errs = Vec::from_iter(restored.err());
    for op in applied.ops.iter().rev() {
        let undone = match (&op.written, &op.old_bytes) {
            (Some(hash), old) => change_owned(&op.path, hash, old.as_deref()).map(drop),
            (None, Some(old)) => write_new(&op.path, old).map(drop),
            (None, None) => Ok(()),
        };
        errs.extend(undone.err());
    }
    for dir in applied.created_dirs.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}
