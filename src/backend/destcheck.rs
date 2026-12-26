// Whether a destination takes a write: a local one is checked before the reply, one on a server by the worker that writes.
use super::super::op_err;
use super::DEST_REPLACED;
use crate::backend::menu_actions::Selected;
use crate::error::{from_io, FleaError};
use std::path::PathBuf;

// held is the directory the asker was shown, so another folder or a link that took its name is refused.
pub(crate) fn checked_dest(
    dest: &str,
    require_writable: bool,
    held: Option<(u64, u64)>,
) -> Result<PathBuf, FleaError> {
    let body = crate::backend::iomount::mount_body();
    checked_dest_in(
        dest,
        &body,
        require_writable,
        held.map(|h| Selected::opened(dest, h)),
    )
}

// body is the mount table read when the request arrived, so a worker decides by the same mounts as the loop.
pub(crate) fn checked_dest_in(
    dest: &str,
    body: &str,
    require_writable: bool,
    held: Option<Selected>,
) -> Result<PathBuf, FleaError> {
    let p = flea::bytename::exact(dest);
    if !p.is_absolute() {
        return Err(op_err(
            "transfer",
            dest,
            "a destination must be an absolute path",
        ));
    }
    let owned = p.clone();
    let dest_owned = dest.to_string();
    crate::backend::iomount::call(&p, body, "transfer", move || {
        let refuse = |msg| Err(op_err("transfer", &dest_owned, msg));
        match owned.metadata() {
            _ if held.is_some_and(|held| held.current().is_err()) => refuse(DEST_REPLACED),
            Ok(m) if !m.is_dir() => refuse("the destination is not a folder"),
            Ok(_) if require_writable && !crate::backend::ops::dir_writable(&owned) => {
                refuse("that folder cannot be written")
            }
            Ok(_) => Ok(owned),
            Err(e) => Err(from_io("transfer", &dest_owned, &e)),
        }
    })
    .unwrap_or_else(Err)
}

// The check still owed for a folder on a server, which would hold the loop if the server stopped answering.
pub(crate) struct Later {
    dest: String,
    body: String,
    held: Option<(u64, u64)>,
}

impl Later {
    pub(crate) fn check(self) -> Result<PathBuf, FleaError> {
        let held = self.held.map(|held| Selected::opened(&self.dest, held));
        checked_dest_in(&self.dest, &self.body, true, held)
    }
}

// The destination of a write that lands beside the loop: checked now when it is local, by its worker otherwise.
pub(crate) fn dest_or_later(
    dest: &str,
    held: Option<(u64, u64)>,
) -> Result<(PathBuf, Option<Later>), FleaError> {
    let path = flea::bytename::exact(dest);
    if !path.is_absolute() || crate::backend::iomount::remote_mount(&path).is_none() {
        return Ok((checked_dest(dest, true, held)?, None));
    }
    let later = Later {
        dest: dest.to_string(),
        body: crate::backend::iomount::mount_body(),
        held,
    };
    Ok((path, Some(later)))
}
