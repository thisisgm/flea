// Removes an item this process made, and never one that took its name after the last check.
use super::privatedir::{self, exclusive, PrivateDir};
use super::ItemIdentity;
use crate::error::io_message;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::Path;

#[derive(Debug)]
pub(crate) enum Refused {
    Io(io::Error),
    Returned(io::Error, Box<ItemIdentity>),
    // Another item holds the name, and it is back there.
    Replaced,
    // The item could not go back, because its name was taken again; it stays in the private folder it was judged in.
    Kept(privatedir::Kept),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Io(error) | Refused::Returned(error, _) => f.write_str(&io_message(error)),
            Refused::Replaced => f.write_str("another item took its name"),
            Refused::Kept(kept) => write!(f, "the item at that name was {kept}"),
        }
    }
}

// unlink takes a name and not an item, so the item moves into a private folder and is judged and removed there, down to
// the interval `unlink_if` names. The answer is the folder the item was taken from, still held open, whatever `path`
// leads to by then.
pub(crate) fn remove(
    path: &Path,
    ours: impl Fn(&ItemIdentity) -> bool,
) -> Result<(File, ItemIdentity), Refused> {
    remove_with(path, |private| private.unlink_if(|there| ours(&ItemIdentity::record(there))))
}

// Claims a path before deciding what can safely be removed through that private name.
pub(crate) fn remove_with(
    path: &Path,
    remove: impl FnOnce(&PrivateDir) -> io::Result<bool>,
) -> Result<(File, ItemIdentity), Refused> {
    let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else {
        return Err(Refused::Io(ErrorKind::InvalidInput.into()));
    };
    // The folder is held open, so an item that goes back returns to the one it came from, whatever that is called by then.
    let mut private = PrivateDir::claiming(parent, leaf).map_err(Refused::Io)?;
    let folder = private.serves().map_err(Refused::Io)?;
    #[cfg(test)]
    crate::backend::opsreq::destdir::test_hook::passed(path);
    // Both moves are the atomic one: a mount without it refuses the claim here, or keeps the item below.
    if let Err(error) = exclusive(&private.beside(), &private.item()) {
        if !private.crosses(&error) {
            return Err(Refused::Io(error));
        }
        private = private.inside().map_err(Refused::Io)?;
        exclusive(&private.beside(), &private.item()).map_err(Refused::Io)?;
    }
    let (from, claimed) = (private.beside(), private.item());
    #[cfg(test)]
    privatedir::faults::claimed(&claimed);
    let refused = match remove(&private) {
        Ok(true) => return Ok(folder),
        Ok(false) => Refused::Replaced,
        Err(error) => Refused::Io(error),
    };
    Err(match exclusive(&claimed, &from) {
        Ok(()) => refused,
        Err(_) => Refused::Kept(private.place()),
    })
}

#[cfg(test)]
#[path = "leafclaim_tests.rs"]
mod tests;

#[path = "copyclaim_recovery.rs"]
pub(crate) mod recovery;

use std::collections::HashMap;
use std::path::PathBuf;

// A copy Undo holds one reclaimable folder per destination parent for the whole pass.
#[derive(Default)]
pub(crate) struct CopyClaims {
    parents: HashMap<PathBuf, Option<PrivateDir>>,
}

fn unavailable(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::Unsupported | ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
        || error.raw_os_error() == Some(libc::EXDEV)
}

fn direct_remove(path: &Path, expected: &ItemIdentity, remove: impl FnOnce(&Path, bool) -> io::Result<bool>) -> Result<(), Refused> {
    let found = path.symlink_metadata().map_err(Refused::Io)?;
    if !expected.unchanged_for_move(&ItemIdentity::record(&found)) {
        return Err(Refused::Replaced);
    }
    remove(path, false).map_err(Refused::Io)?.then_some(()).ok_or(Refused::Replaced)
}

impl CopyClaims {
    pub(crate) fn remove(
        &mut self,
        path: &Path,
        expected: &ItemIdentity,
        skip_claim: bool,
        remove: impl FnOnce(&Path, bool) -> io::Result<bool>,
    ) -> Result<(), Refused> {
        let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else {
            return Err(Refused::Io(ErrorKind::InvalidInput.into()));
        };
        if skip_claim {
            return direct_remove(path, expected, remove);
        }
        let slot = match self.parents.entry(parent.to_path_buf()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let private = match PrivateDir::reclaimable(parent, leaf) {
                    Ok(private) => Some(private),
                    Err(error) if unavailable(&error) => None,
                    Err(error) => return Err(Refused::Io(error)),
                };
                entry.insert(private)
            }
        };
        let Some(private) = slot else {
            return direct_remove(path, expected, remove);
        };
        private.set_leaf(leaf);
        let (from, claimed) = (private.beside(), private.item());
        let before = from.symlink_metadata().map_err(Refused::Io)?;
        if !expected.unchanged_for_move(&ItemIdentity::record(&before)) {
            return Err(Refused::Replaced);
        }
        let mut record = match recovery::Record::prepare(private, expected) {
            Ok(record) => record,
            Err(error) if unavailable(&error) => return direct_remove(path, expected, remove),
            Err(error) => return Err(Refused::Io(error)),
        };
        #[cfg(test)]
        crate::backend::opsreq::destdir::test_hook::passed(path);
        if let Err(error) = exclusive(&from, &claimed) {
            if unavailable(&error) {
                *slot = None;
                return direct_remove(path, expected, remove);
            }
            return Err(Refused::Io(error));
        }
        #[cfg(test)]
        privatedir::faults::claimed(&claimed);
        let verified = claimed.symlink_metadata().map(|meta| ItemIdentity::record(&meta));
        let refused = match verified.as_ref() {
            Ok(now) if expected.unedited(now) => match remove(&claimed, true) {
                Ok(true) => return Ok(()),
                Ok(false) => Refused::Replaced,
                Err(error) => Refused::Io(error),
            },
            Ok(_) => Refused::Replaced,
            Err(_) => Refused::Io(io::Error::other("the claimed item could not be verified")),
        };
        // A rename changes ctime. Refresh it only when both sides of the return still describe the verified item.
        let intact = if !expected.is_dir() && matches!(&refused, Refused::Io(_)) {
            claimed.symlink_metadata().ok().map(|meta| ItemIdentity::record(&meta))
                .filter(|now| verified.as_ref().is_ok_and(|was| was.unchanged_for_move(now)))
                .filter(|now| expected.unedited(now))
        } else {
            None
        };
        if exclusive(&claimed, &from).is_err() {
            if let Some(record) = record.as_mut() {
                record.keep();
            }
            return Err(Refused::Kept(private.place()));
        }
        match (intact, refused) {
            (Some(was), Refused::Io(error)) => {
                if let Ok(meta) = from.symlink_metadata()
                    && let now = ItemIdentity::record(&meta)
                    && was.unedited(&now)
                {
                    return Err(Refused::Returned(error, Box::new(now)));
                }
                Err(Refused::Io(error))
            }
            (_, refused) => Err(refused),
        }
    }
}
