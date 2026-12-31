//! Row identity snapshots and arm target validation for terminal re-lists.
use super::super::model::{Model, Row};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash as _, Hasher as _},
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq, Eq)]
pub(in crate::tui) struct RowIdentity {
    pub(in crate::tui) path: PathBuf,
    pub(in crate::tui) source: Option<String>,
    pub(in crate::tui) directory: bool,
    pub(in crate::tui) mode: usize,
    pub(in crate::tui) size: usize,
    pub(in crate::tui) modified: i64,
    pub(in crate::tui) link: String,
}

impl RowIdentity {
    pub(in crate::tui) fn from_parts(path: PathBuf, row: &Row, source: Option<&str>) -> Self {
        Self {
            path,
            source: source.map(str::to_owned),
            directory: row.directory,
            mode: row.mode,
            size: row.size,
            modified: row.modified,
            link: row.link.clone(),
        }
    }

    pub(in crate::tui) fn from_row(dir: &Path, row: &Row, source: Option<&str>) -> Self {
        Self::from_parts(dir.join(flea::bytename::text_path(&row.name)), row, source)
    }

    pub(in crate::tui) fn matches_row(&self, dir: &Path, row: &Row, source: Option<&str>) -> bool {
        if self.directory != row.directory
            || self.mode != row.mode
            || self.size != row.size
            || self.modified != row.modified
            || self.link != row.link
            || self.source.as_deref() != source
        {
            return false;
        }
        let name = flea::bytename::text_path(&row.name);
        if name.is_absolute() {
            self.path == name
        } else {
            self.path.strip_prefix(dir).is_ok_and(|tail| tail == name)
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::tui) struct TargetSnapshot {
    rows_rev: u64,
    row: RowIdentity,
}

#[cfg(test)]
impl TargetSnapshot {
    pub(in crate::tui::relist) fn path_ptr(&self) -> *const u8 {
        self.row.path.as_os_str().as_encoded_bytes().as_ptr()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::tui) enum ArmTargets {
    Folder(PathBuf),
    Cursor {
        rows_rev: u64,
        cursor: usize,
        row: RowIdentity,
    },
    Marked {
        rows_rev: u64,
        path: PathBuf,
        count: usize,
        hash: u64,
        rows: Option<Vec<(usize, RowIdentity)>>,
    },
}

fn row_identity_of(model: &Model, index: usize, row: &Row) -> RowIdentity {
    RowIdentity::from_row(
        &model.path,
        row,
        model.row_sources.get(&index).map(String::as_str),
    )
}

fn row_identity(model: &Model) -> Option<RowIdentity> {
    if !model.selected.is_empty() {
        return None;
    }
    let row = model.rows.get(&model.cursor)?;
    let path = model.current_path()?;
    Some(RowIdentity::from_parts(
        path,
        row,
        model.row_sources.get(&model.cursor).map(String::as_str),
    ))
}

pub(in crate::tui) fn target_snapshot(model: &Model) -> Option<TargetSnapshot> {
    Some(TargetSnapshot {
        rows_rev: model.rows_rev,
        row: row_identity(model)?,
    })
}

pub(in crate::tui) fn same_proven_target(
    seen: Option<&TargetSnapshot>,
    current: Option<&TargetSnapshot>,
) -> bool {
    match (seen, current) {
        (Some(before), Some(now)) => {
            before.row == now.row && (before.rows_rev == now.rows_rev || before.row.source.is_some())
        }
        _ => false,
    }
}

pub(in crate::tui) fn arm_targets(model: &Model, action: &str) -> Option<ArmTargets> {
    if action == "pasteArm" {
        return Some(ArmTargets::Folder(model.path.clone()));
    }
    if !model.selected.is_empty() {
        let mut hasher = DefaultHasher::new();
        for &idx in &model.selected {
            idx.hash(&mut hasher);
        }
        let rows = if model.selected.len() <= model.rows.len()
            && model
                .selected
                .iter()
                .all(|idx| model.rows.contains_key(idx) && model.row_sources.contains_key(idx))
        {
            let mut out = Vec::with_capacity(model.selected.len());
            for &idx in &model.selected {
                let row = model.rows.get(&idx)?;
                out.push((idx, row_identity_of(model, idx, row)));
            }
            Some(out)
        } else {
            None
        };
        return Some(ArmTargets::Marked {
            rows_rev: model.rows_rev,
            path: model.path.clone(),
            count: model.selected.len(),
            hash: hasher.finish(),
            rows,
        });
    }
    let row = row_identity(model)?;
    Some(ArmTargets::Cursor {
        rows_rev: model.rows_rev,
        cursor: model.cursor,
        row,
    })
}

pub(in crate::tui) fn arm_targets_match(armed: &ArmTargets, current: &ArmTargets) -> bool {
    match (armed, current) {
        (ArmTargets::Folder(before), ArmTargets::Folder(now)) => before == now,
        (
            ArmTargets::Cursor {
                rows_rev: rev_a,
                cursor: cur_a,
                row: row_a,
            },
            ArmTargets::Cursor {
                rows_rev: rev_b,
                cursor: cur_b,
                row: row_b,
            },
        ) => cur_a == cur_b && row_a == row_b && (rev_a == rev_b || row_a.source.is_some()),
        (
            ArmTargets::Marked {
                rows_rev: rev_a,
                path: path_a,
                count: count_a,
                hash: hash_a,
                rows: rows_a,
            },
            ArmTargets::Marked {
                rows_rev: rev_b,
                path: path_b,
                count: count_b,
                hash: hash_b,
                rows: rows_b,
            },
        ) => {
            path_a == path_b
                && count_a == count_b
                && hash_a == hash_b
                && (rev_a == rev_b || (rows_a.is_some() && rows_a == rows_b))
        }
        _ => false,
    }
}

pub(in crate::tui) fn arm_still_valid(model: &Model, armed: &ArmTargets) -> bool {
    let action = match armed {
        ArmTargets::Folder(_) => "pasteArm",
        _ => "trashArm",
    };
    arm_targets(model, action).is_some_and(|current| arm_targets_match(armed, &current))
}
