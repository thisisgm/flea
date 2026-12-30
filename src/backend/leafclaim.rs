// Removes an item this process made, and never one that took its name after the last check.
use super::privatedir::{self, exclusive, PrivateDir};
use super::ItemIdentity;
use crate::error::io_message;
use std::fs::{File, Metadata};
use std::io::{self, ErrorKind};
use std::path::Path;

#[derive(Debug)]
pub(crate) enum Refused {
    Io(io::Error),
    Returned(io::Error, Box<Metadata>),
    // The recovery record could not be saved, so the item was never touched.
    Unsaved(io::Error),
    // Another item holds the name, and it is back there.
    Replaced,
    // The item could not go back, because its name was taken again; it stays in the private folder it was judged in.
    Kept(Retained),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Io(error) | Refused::Returned(error, _) => f.write_str(&io_message(error)),
            Refused::Unsaved(error) => write!(f, "its recovery record could not be saved: {}", io_message(error)),
            Refused::Replaced => f.write_str("another item took its name"),
            Refused::Kept(kept) => write!(f, "the item at that name was {kept}"),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Retained(pub(crate) privatedir::Kept, pub(crate) io::Error);

impl std::fmt::Display for Retained {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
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
        Err(error) => Refused::Kept(Retained(private.place(), error)),
    })
}

#[cfg(test)]
pub(crate) fn test_unlink_error() -> Option<io::Error> {
    privatedir::faults::UNLINK.take().map(io::Error::from_raw_os_error)
}

#[cfg(test)]
#[path = "leafclaim_tests.rs"]
mod tests;

#[path = "copyclaim_recovery.rs"]
pub(crate) mod recovery;

use std::collections::VecDeque;
use std::path::PathBuf;

// A copy Undo holds one reclaimable folder per destination parent for the whole pass.
#[derive(Default)]
pub(crate) struct CopyClaims {
    parents: VecDeque<(PathBuf, Option<PrivateDir>)>,
    records: recovery::Directory,
}

fn unavailable(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::Unsupported | ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
        || error.raw_os_error() == Some(libc::EXDEV)
}

fn direct_remove(path: &Path, expected: &ItemIdentity, remove: impl FnOnce(&Path, bool) -> Result<bool, Refused>) -> Result<(), Refused> {
    let found = path.symlink_metadata().map_err(Refused::Io)?;
    if !expected.unchanged_for_move(&ItemIdentity::record(&found)) {
        return Err(Refused::Replaced);
    }
    remove(path, false)?.then_some(()).ok_or(Refused::Replaced)
}

// Without a private folder the unlink follows a look at the name, so a folder others can write to refuses instead.
fn unclaimed(path: &Path, why: io::Error, expected: &ItemIdentity, remove: impl FnOnce(&Path, bool) -> Result<bool, Refused>) -> Result<(), Refused> {
    if path.parent().is_none_or(privatedir::place::others_can_swap) {
        return Err(Refused::Io(match why.kind() {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => why,
            _ => io::Error::other(NO_PLACE),
        }));
    }
    direct_remove(path, expected, remove)
}

// A fresh server look still needs a parent whose entries other users cannot swap.
pub(crate) fn check_share_parent(path: &Path) -> Result<(), Refused> {
    if path.parent().and_then(|parent| parent.metadata().ok()).is_some_and(|meta| privatedir::place::keeps_names(&meta)) {
        Ok(())
    } else {
        Err(Refused::Io(io::Error::other(NO_PLACE)))
    }
}

const NO_PLACE: &str = "others can write to this folder and its drive has no private place to undo the copy from";

impl CopyClaims {
    pub(crate) fn forget_below(&mut self, folder: &Path) {
        self.parents.retain(|(key, _)| !key.starts_with(folder));
    }

    pub(crate) fn remove(
        &mut self,
        path: &Path,
        expected: &ItemIdentity,
        skip_claim: bool,
        remove: impl FnOnce(&Path, bool) -> io::Result<bool>,
    ) -> Result<(), Refused> {
        self.remove_from(path, path, expected, skip_claim, remove)
    }

    pub(crate) fn remove_from(
        &mut self,
        path: &Path,
        shown: &Path,
        expected: &ItemIdentity,
        skip_claim: bool,
        remove: impl FnOnce(&Path, bool) -> io::Result<bool>,
    ) -> Result<(), Refused> {
        self.remove_checked(path, shown, expected, skip_claim, |at, claimed| {
            remove(at, claimed).map_err(Refused::Io)
        })
    }

    pub(crate) fn remove_checked(
        &mut self,
        path: &Path,
        shown: &Path,
        expected: &ItemIdentity,
        skip_claim: bool,
        remove: impl FnOnce(&Path, bool) -> Result<bool, Refused>,
    ) -> Result<(), Refused> {
        let (Some(parent), Some(key), Some(leaf)) = (path.parent(), shown.parent(), path.file_name()) else {
            return Err(Refused::Io(ErrorKind::InvalidInput.into()));
        };
        if skip_claim {
            return direct_remove(path, expected, remove);
        }
        // At most 16 parents, each holding two or three descriptors. The public spelling is stable across fd opens.
        const MAX_PARENTS: usize = 16;
        let slot = if let Some(index) = self.parents.iter().position(|(name, _)| name == key) {
            &mut self.parents[index].1
        } else {
            if self.parents.len() == MAX_PARENTS {
                self.parents.pop_front();
            }
            let private = match PrivateDir::reclaimable(parent, leaf) {
                Ok(private) => Some(private),
                Err(error) if unavailable(&error) => None,
                Err(error) => return Err(Refused::Io(error)),
            };
            let index = self.parents.len();
            self.parents.push_back((key.to_path_buf(), private));
            &mut self.parents[index].1
        };
        let Some(private) = slot else {
            return unclaimed(path, ErrorKind::Unsupported.into(), expected, remove);
        };
        if !private.serves_parent(parent).map_err(Refused::Io)? {
            return Err(Refused::Replaced);
        }
        private.set_leaf(leaf);
        let (from, claimed) = (private.beside(), private.item());
        let before = from.symlink_metadata().map_err(Refused::Io)?;
        if !expected.unchanged_for_move(&ItemIdentity::record(&before)) {
            return Err(Refused::Replaced);
        }
        // No record means no claim: the item keeps its public name, and nothing is unlinked there unguarded.
        let mut record = recovery::Record::prepare(&mut self.records, private, expected)
            .map_err(Refused::Unsaved)?;
        #[cfg(test)]
        crate::backend::opsreq::destdir::test_hook::passed(path);
        if let Err(error) = exclusive(&from, &claimed) {
            if unavailable(&error) {
                *slot = None;
                return unclaimed(path, error, expected, remove);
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
                Err(kept @ Refused::Kept(_)) => {
                    if let Some(record) = record.as_mut() {
                        record.keep();
                    }
                    return Err(kept);
                }
                Err(error) => error,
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
        if let Err(error) = exclusive(&claimed, &from) {
            if let Some(record) = record.as_mut() {
                record.keep();
            }
            return Err(Refused::Kept(Retained(private.place(), error)));
        }
        match (intact, refused) {
            (Some(was), Refused::Io(error)) => {
                if let Ok(meta) = from.symlink_metadata()
                    && was.unedited(&ItemIdentity::record(&meta))
                {
                    return Err(Refused::Returned(error, Box::new(meta)));
                }
                Err(Refused::Io(error))
            }
            (_, refused) => Err(refused),
        }
    }
}
