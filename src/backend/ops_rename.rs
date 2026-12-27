use super::{name_refusal, named};
use crate::backend::{renamecompat, undo::{self, ItemIdentity, Step}};
use crate::error::FleaError;
use std::path::{Path, PathBuf};

// Answers the new path and the step that puts the old name back; a failure answers no step, a kept copy included, because none of undo.rs's four shapes can say which of the two names is whole.
pub fn rename(path: &Path, to_name: &str) -> Result<(PathBuf, Vec<Step>), FleaError> {
    rename_in(path, to_name, None)
}

pub(in crate::backend) fn rename_at(path: &Path, to_name: &str, io_parent: &Path) -> Result<(PathBuf, Vec<Step>), FleaError> {
    rename_in(path, to_name, Some(io_parent))
}

fn rename_in(path: &Path, to_name: &str, io_parent: Option<&Path>) -> Result<(PathBuf, Vec<Step>), FleaError> {
    if let Some(refusal) = name_refusal(to_name) {
        return Err(named("rename", path, refusal));
    }
    let parent = path.parent().unwrap_or(Path::new("/"));
    // The destination's own rules refuse before the syscall, so vfat answers the character, not EINVAL.
    if let Some(refusal) = crate::backend::fsname::refuse_in(parent, to_name) {
        return Err(named("rename", path, &refusal));
    }
    let to = parent.join(to_name);
    if to == path {
        // Renaming a file to its own name is not a failure and is not work, so it records nothing.
        return Ok((to, Vec::new()));
    }
    let io_from = io_parent.zip(path.file_name()).map(|(dir, leaf)| dir.join(leaf));
    let io_to = io_parent.map(|dir| dir.join(to_name));
    let from_path = io_from.as_deref().unwrap_or(path);
    let to_path = io_to.as_deref().unwrap_or(&to);
    let report = |mut error: FleaError| {
        if let Some(io_parent) = io_parent
            && let Ok(suffix) = Path::new(&error.path).strip_prefix(io_parent)
        {
            error.path = parent.join(suffix).to_string_lossy().into_owned();
        }
        error
    };
    let before = ItemIdentity::inspect(from_path).map_err(report)?;
    // A case-only rename on a case-insensitive filesystem stats as the source itself.
    if ItemIdentity::inspect(to_path).is_ok_and(|same| same.same_item(&before)) {
        renamecompat::case_twin_move(from_path, to_path).map_err(report)?;
    } else {
        renamecompat::rename_path(from_path, to_path).map_err(report)?;
        // A same-filesystem rename is atomic, so its folder confirmation stays best effort.
        let mut confirm = crate::backend::durable::Durability::begin(to_path);
        if confirm.durable {
            confirm.touch(to_path.parent().unwrap_or(parent));
            if let Err(error) = confirm.flush_dirs() {
                eprintln!("flea: rename {} landed but the drive did not confirm the folder: {}", to.display(), error);
            }
        }
    }
    let step = if io_parent.is_some() {
        let after = ItemIdentity::inspect(to_path).map_err(|_| {
            crate::backend::opsreq::op_err("journal", &to.to_string_lossy(), landed::NOT_UNDOABLE)
        })?;
        undo::moved_with_identity(path, &to, before, after)
    } else {
        landed::step(path, &to, before)?
    };
    Ok((to, vec![step]))
}

#[path = "renamelanded.rs"]
mod landed;
