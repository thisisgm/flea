// GVFS same-directory hidden claim fallback and crash recovery when a server denies moves into a new folder.
use super::lend::{Folder, Holder, Locked};
use super::recovery::{optional_identity, reviewed_parent, Recovery, FINISHED};
use super::{fd_path, Identity, Node};
use crate::backend::trashmanifest::{Op, Outcome, Records, Refusal, Refuse};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::{Path, PathBuf};

const CLAIM_PREFIX: &[u8] = b"flea same-dir claim 1 ";
// Node records are at least 7 u64 fields (56 bytes), so shorter tail entries cannot be valid tree nodes.
const MIN_NODE_BYTES: usize = 7 * 8;
// Max framed claim record (2*8 length bytes + prefix + 20-digit u64 = 58); below smallest framed node (72).
const MAX_CLAIM_FRAME_BYTES: u64 = 16 + CLAIM_PREFIX.len() as u64 + 20;

pub(super) fn is_gvfs(path: &Path) -> bool {
    let real = crate::backend::extclass::gvfs_class(path).is_some();
    #[cfg(test)]
    let real = real || simulated_gvfs();
    real
}

#[cfg(test)]
pub(super) fn simulated_gvfs() -> bool {
    tests::simulated_gvfs()
}

// Sample claim name: ".flea-delete-42-0.entry-0" for a root item, or ".entry-<offset>" for a tree child.
pub(super) fn claim_name(quarantine_name: &str, offset: u64) -> OsString {
    OsString::from(format!("{quarantine_name}.entry-{offset}"))
}

pub(super) fn encode_claim_offset(offset: u64) -> Vec<u8> {
    format!("flea same-dir claim 1 {offset}").into_bytes()
}

pub(super) fn hidden_path(source: &Path, relative: &Path, hidden: &OsStr) -> PathBuf {
    if relative.as_os_str().is_empty() {
        source
            .parent()
            .map_or_else(|| PathBuf::from(hidden), |parent| parent.join(hidden))
    } else {
        match relative.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => source.join(dir).join(hidden),
            _ => source.join(hidden),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClaimPlace {
    Quarantine,
    SameDir,
}

pub(super) struct SameDirFallback<'a> {
    pub(super) prefix: &'a str,
    pub(super) source: &'a Path,
    pub(super) place: &'a mut ClaimPlace,
    pub(super) journal: &'a mut Recovery,
}

pub(super) struct ClaimSlot<'a> {
    pub(super) quarantine: &'a File,
    pub(super) offset: u64,
    pub(super) fallback: Option<SameDirFallback<'a>>,
}

pub(super) enum ClaimError {
    NotApplied(String),
    Refused(Refusal),
}

// Record and sync the claimed offset before renaming; if rename errors after applying, keep the record as Stuck.
pub(super) fn claim_same_dir(
    locked: &mut Locked<'_>,
    journal: &mut Recovery,
    parent: &File,
    name: &OsStr,
    hidden: &OsStr,
    kept: PathBuf,
    offset: u64,
) -> Result<(), ClaimError> {
    if let Err(error) = journal.record_same_dir_claim(offset) {
        return Err(ClaimError::Refused(error));
    }
    match locked.rename(parent, name, parent, hidden) {
        Ok(()) => Ok(()),
        Err(reason) => match optional_identity(&fd_path(parent, hidden)) {
            Ok(None) => {
                journal.clear_same_dir_claim();
                Err(ClaimError::NotApplied(reason))
            }
            Ok(Some(_)) | Err(_) => Err(ClaimError::Refused(
                Refusal::new(
                    Outcome::Stuck(Op::Delete, kept),
                    format!(
                        "Same-folder claim rename failed while hidden item may exist: {reason}"
                    ),
                )
                .because(reason),
            )),
        },
    }
}

pub(super) struct SameDirRecovery<'a> {
    pub(super) records: &'a Records,
    pub(super) tree_start: u64,
    pub(super) source: &'a Path,
    pub(super) parent: &'a File,
    pub(super) name: &'a OsStr,
    pub(super) quarantine: &'a File,
    pub(super) quarantine_name: &'a str,
    pub(super) payload: &'a Identity,
}

// Read the final record; if a kill or full disk left a truncated claim tail, scan forward to the last whole entry.
pub(super) fn last_record(records: &Records, tree_start: u64) -> Result<Option<Vec<u8>>, Refusal> {
    let total_end = records.end();
    if total_end <= tree_start {
        return Ok(None);
    }
    let mut end = total_end;
    let error = match records.previous(&mut end) {
        Ok(Some(bytes)) if end >= tree_start => return Ok(Some(bytes)),
        Ok(_) => "Truncated Trash review record.".into(),
        Err(error) => error,
    };
    let mut cursor = tree_start;
    let mut last = None;
    while cursor < total_end {
        let before = cursor;
        match records.next(&mut cursor) {
            Ok(Some(bytes)) => last = Some(bytes),
            Ok(None) => break,
            Err(_) if total_end - before < MAX_CLAIM_FRAME_BYTES => return Ok(last),
            Err(scan_err) => {
                return Err(Refusal::changed(format!(
                    "Recovery record unreadable: {scan_err}"
                )));
            }
        }
    }
    Err(Refusal::changed(format!(
        "Recovery record unreadable: {error}"
    )))
}

fn last_claim_offset(records: &Records, tree_start: u64) -> Result<Option<u64>, Refusal> {
    let Some(last) = last_record(records, tree_start)? else {
        return Ok(None);
    };
    if last == FINISHED {
        return Ok(None);
    }
    let Some(rest) = last.strip_prefix(CLAIM_PREFIX) else {
        if last.len() < MIN_NODE_BYTES {
            return Err(Refusal::changed("Unrecognized recovery tail record."));
        }
        return Ok(None);
    };
    let offset = std::str::from_utf8(rest)
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|at| format!("{at}").as_bytes() == rest)
        .changed("Unrecognized recovery claim offset.")?;
    Ok(Some(offset))
}

pub(super) fn recover_same_dir(
    ctx: &SameDirRecovery<'_>,
    opened: &mut Option<PathBuf>,
) -> Result<(), Refusal> {
    let Some(at) = last_claim_offset(ctx.records, ctx.tree_start)? else {
        return Ok(());
    };
    if at == 0 {
        let hidden = claim_name(ctx.quarantine_name, 0);
        let previous = opened.replace(hidden_path(ctx.source, Path::new(""), &hidden));
        let Some(current) = optional_identity(&fd_path(ctx.parent, &hidden))? else {
            *opened = previous;
            return Ok(());
        };
        if !ctx.payload.matches_survivor(&current) {
            return Err(Refusal::changed(
                "Claimed recovery item changed; data was preserved.",
            ));
        }
        Locked::item(ctx.parent, &hidden, ctx.payload, 0, ctx.quarantine)
            .rename(ctx.parent, &hidden, ctx.parent, ctx.name)
            .map_err(|e| {
                Refusal::changed(format!(
                    "Could not return interrupted item without overwriting: {e}"
                ))
            })?;
        return Ok(());
    }
    let mut offset = ctx
        .tree_start
        .checked_add(at)
        .changed("Invalid recovery child offset.")?;
    let bytes = ctx
        .records
        .next(&mut offset)
        .changed("Recovery record unreadable")?
        .changed("Recovery child has no review record.")?;
    let node = Node::decode(&bytes)?;
    if node.relative.as_os_str().is_empty() {
        return Err(Refusal::changed(
            "Unrecognized recovery data; no item was moved.",
        ));
    }
    let hidden = claim_name(ctx.quarantine_name, at);
    let hidden_full = hidden_path(ctx.source, &node.relative, &hidden);
    let previous = opened.replace(hidden_full.clone());
    let (child_parent, child_name, reviewed) = match reviewed_parent(
        ctx.records,
        ctx.tree_start,
        ctx.parent,
        ctx.name,
        &node.relative,
        ctx.payload,
        (&super::recovery::mount_view::MountView::as_saved(), false),
    ) {
        Ok(found) => found,
        Err(err) => {
            if matches!(optional_identity(&fd_path(ctx.parent, ctx.name)), Ok(None)) {
                return Err(Refusal::said(format!(
                    "Flea found an interrupted deletion for {}; its folder is gone (moved or already deleted), and the recovery record was kept.",
                    hidden_full.display()
                )));
            }
            return Err(err);
        }
    };
    let Some(current) = optional_identity(&fd_path(&child_parent, &hidden))? else {
        *opened = previous;
        return Ok(());
    };
    if !node.identity.matches_survivor(&current) {
        return Err(Refusal::changed(
            "Claimed recovery child changed; no item was moved.",
        ));
    }
    let folder = match reviewed {
        Some((dir_id, dir_at)) => Folder::reviewed(
            child_parent
                .try_clone()
                .changed("Could not hold a recovery folder")?,
            &dir_id,
            dir_at,
            ctx.quarantine,
        ),
        None => None,
    };
    Locked::item(&child_parent, &hidden, &node.identity, at, ctx.quarantine)
        .within(folder.map(Holder::Reviewed))
        .rename(&child_parent, &hidden, &child_parent, &child_name)
        .map_err(|e| {
            Refusal::changed(format!(
                "Could not return interrupted child without overwriting: {e}"
            ))
        })?;
    Ok(())
}

#[cfg(test)]
#[path = "gvfs_claim_tests.rs"]
mod tests;
