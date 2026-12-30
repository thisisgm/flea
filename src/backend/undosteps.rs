// The journal steps for an item that a copy or a move put in place.
use super::{ItemIdentity, Step};
use crate::backend::copymanifest::Handle;
use crate::error::FleaError;
use std::path::Path;

// The step for whatever has the name now, for tests that stand in for a copy.
#[cfg(test)]
pub fn copied(
    from: &Path,
    to: &Path,
    source: ItemIdentity,
) -> Result<Step, FleaError> {
    Ok(copied_as(from, to, source, ItemIdentity::inspect(to)?))
}

// The plain copy step for a destination the caller already inspected, so a batch reading the mount table once builds the same step.
pub fn copied_as(
    from: &Path,
    to: &Path,
    source: ItemIdentity,
    created: ItemIdentity,
) -> Step {
    Step::Copied {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        source,
        created,
        manifest: None,
        manifest_nonce: None,
        merge: false,
        rename_fat: false,
    }
}

// A failed or cancelled tree copy carries what it managed to create; a success keeps the plain step.
pub fn copied_partial(
    from: &Path,
    to: &Path,
    source: ItemIdentity,
    manifest: Option<Handle>,
) -> Result<Step, FleaError> {
    Ok(Step::Copied {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        source,
        created: ItemIdentity::inspect(to)?,
        manifest,
        manifest_nonce: None,
        merge: false,
        rename_fat: false,
    })
}

// A merge top journals what it created the same way, but never takes the whole-tree fallback.
pub fn merged_partial(
    from: &Path,
    to: &Path,
    source: ItemIdentity,
    manifest: Option<Handle>,
) -> Result<Step, FleaError> {
    let mut step = copied_partial(from, to, source, manifest)?;
    if let Step::Copied { merge, .. } = &mut step {
        *merge = true;
    }
    Ok(step)
}

pub fn moved(
    from: &Path,
    to: &Path,
    before: ItemIdentity,
) -> Result<Step, FleaError> {
    let pinned = crate::backend::opsreq::destdir::resolve_held_existing(to)
        .map_err(|e| e.to_write_error("move", to))?;
    let after = ItemIdentity::inspect(pinned.path())?;
    Ok(moved_with_identity(from, to, before, after))
}

pub(in crate::backend) fn moved_with_identity(
    from: &Path,
    to: &Path,
    before: ItemIdentity,
    after: ItemIdentity,
) -> Step {
    Step::Moved {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        before,
        after,
        rename_fat: false,
    }
}
