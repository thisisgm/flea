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
    // Another item holds the name, and it is back there.
    Replaced,
    // The item could not go back, because its name was taken again; it stays in the private folder it was judged in.
    Kept(privatedir::Kept),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Io(error) => f.write_str(&io_message(error)),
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
