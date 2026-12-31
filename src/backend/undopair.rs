// A Replace made with a link is undone as a pair: the link goes, and the item it replaced returns to the folder the link
// was taken from, held open between the two steps. Whatever has that folder's name by then is never written to.
use super::{ItemIdentity, Step};
use crate::backend::collide::kept_in_trash;
use crate::backend::homerestore::RESTORE_TAKEN;
use crate::backend::opsreq::destdir::{spelled, DestDir};
use crate::backend::redo;
use crate::backend::trash::{self, Entry};
use crate::error::{io_message, FleaError};
use flea::bytename::ExactText as _;
use std::fs::File;
use std::path::{Path, PathBuf};

const FOLDER_REPLACED: &str = "its folder was replaced, so undo left it in the Trash";

// The name a link gave up, as its step recorded it, and which held folder it was in.
pub(super) struct Name {
    path: PathBuf,
    folder: usize,
    identity: ItemIdentity,
}

#[derive(Default)]
pub(super) struct Freed {
    // Each folder once, open for the whole pass: the restores into it are synced together at the end.
    folders: Vec<DestDir>,
    pub(super) name: Option<Name>,
    pub(super) copies: super::leafclaim::CopyClaims,
    pub(super) returned: Option<ItemIdentity>,
    // The step stopped on recoverable storage trouble, and a later try has every record it still needs.
    pub(super) unsaved: bool,
    pub(super) damaged_list: bool,
    // What such a stop left of a list of copied files, when some of them had gone.
    pub(super) rest: Option<Step>,
    // The folder an item could not return to after its link had gone: a later Undo returns it there and nowhere else.
    pub(super) left: Option<ItemIdentity>,
}

impl Freed {
    pub(super) fn by_link(&mut self, path: &Path, dir: File, folder: &ItemIdentity) {
        let parent = path.parent().unwrap_or(path);
        let same = |held: &DestDir| {
            *spelled(held.at()) == *parent && held.identity().is_ok_and(|id| id.same_item(folder))
        };
        let known = self.folders.iter().position(same);
        let identity = folder.clone();
        let folder = known.unwrap_or_else(|| {
            self.folders.push(DestDir::taken(dir, folder, parent));
            self.folders.len() - 1
        });
        let path = path.to_path_buf();
        self.name = Some(Name { path, folder, identity });
    }

    // Puts a trashed item back: below the held folder when a link just gave up its name, below the folder its own step
    // names when a failed link left it, else where its record says.
    pub(super) fn restore(&mut self, name: Option<Name>, entry: &Entry) -> Result<(), FleaError> {
        let path = &entry.original;
        let freed = name.filter(|name| name.path == *path);
        let folder = match (freed, &entry.folder) {
            (Some(name), _) => {
                self.left = Some(name.identity);
                name.folder
            }
            (None, Some(folder)) => self.reopen(path, folder)?,
            (None, None) => return trash::restore(entry).map_err(|mut error| {
                if error.path.is_empty() {
                    error.path = path.exact_text().into();
                }
                error
            }),
        };
        let folder = &self.folders[folder];
        let mut held = entry.clone();
        held.original = folder.at().join(path.file_name().unwrap_or_default());
        trash::restore(&held).map(|()| self.left = None).map_err(|e| FleaError {
            path: path.exact_text().into(),
            msg: match folder.say(e.msg) {
                why if why == RESTORE_TAKEN
                    || matches!(
                        e.where_.as_str(),
                        crate::backend::homerestore::INCOMPLETE | crate::backend::homerestore::RESTORED_UNCONFIRMED
                    ) => why,
                why => kept_in_trash(&why),
            },
            ..e
        })
    }

    // Holds the folder the item at `path` was taken from, only while its name still leads there.
    fn reopen(&mut self, path: &Path, folder: &ItemIdentity) -> Result<usize, FleaError> {
        let msg = match redo::reopen(path.parent().unwrap_or(path), folder) {
            Ok(Some(held)) => {
                self.folders.push(held);
                return Ok(self.folders.len() - 1);
            }
            Ok(None) => FOLDER_REPLACED.into(),
            Err(e) => kept_in_trash(&io_message(&e)),
        };
        Err(FleaError {
            where_: "undo".into(),
            path: path.exact_text().into(),
            msg,
        })
    }
}
