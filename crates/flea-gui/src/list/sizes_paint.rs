//! Install bounded size facts and parse dirsized/fsinfo replies for the active listing.
use super::{rest, Held, Reply, Size, State, CAP};
use crate::list::{ListState, ListView};
use flea::{jsondoc::Json, ui_logic_settings_pages::FolderSize};
use std::rc::Rc;

pub(crate) fn parse(document: &Json) -> Result<Option<Reply>, String> {
    let text = |key| {
        document
            .get(key)
            .and_then(Json::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("{key} must be a string"))
    };
    let unsigned = |key| match document.get(key) {
        Some(Json::Num(value)) => value
            .parse::<u64>()
            .map_err(|_| format!("{key} must be an unsigned integer")),
        _ => Err(format!("{key} must be an unsigned integer")),
    };
    Ok(match document.get("t").and_then(Json::as_str) {
        Some("fsinfo") => Some(Reply::Filesystem {
            path: text("path")?,
            class: text("class")?,
        }),
        Some("dirsized") => {
            let listing = document
                .get("listing")
                .map(|_| {
                    unsigned("listing").and_then(|value| {
                        usize::try_from(value).map_err(|_| "listing must fit an index".into())
                    })
                })
                .transpose()?;
            let row = usize::try_from(unsigned("row")?).map_err(|_| "row must fit an index")?;
            let partial = document
                .get("partial")
                .and_then(Json::as_bool)
                .ok_or("partial must be a boolean")?;
            let size = if document.get("items").is_some() {
                Size::items(unsigned("items")?, partial)
            } else {
                Size::bytes(unsigned("bytes")?, partial)
            };
            Some(Reply::Sized {
                listing,
                row,
                size,
                took: rest::took(document),
            })
        }
        _ => None,
    })
}

impl State {
    pub(crate) fn switch_mode(
        &mut self,
        mode: FolderSize,
        backend: &crate::backend::Backend,
        list: &mut ListState,
    ) {
        if self.mode == mode {
            return;
        }
        self.cancel(backend);
        self.reset_mode(mode, list);
    }

    pub(crate) fn reset_mode(&mut self, mode: FolderSize, list: &mut ListState) {
        self.mode = mode;
        self.asked_sizes = false;
        self.sizes = Default::default();
        list.view.folder_size = mode;
        list.clear_folder_sizes();
    }

    pub(super) fn install_held(&mut self, current: &Rc<Held>, list: &mut ListState) {
        if self.mode == FolderSize::Size {
            self.sizes.inlined(&current.rows, current.start, CAP);
        }
        self.held = Rc::clone(current);
        for (at, _) in current.rows.iter().enumerate() {
            let row = current.index_at(at);
            if let Some(size) = self.sizes.size_for(row) {
                list.view.folder_size(current.listing, row, size);
            }
        }
        list.retain_folder_sizes(&self.sizes);
        self.paint_dirty = false;
    }

    pub(super) fn discard_cancelled(&mut self, list: &mut ListState) {
        if std::mem::take(&mut self.paint_dirty) {
            list.retain_folder_sizes(&self.sizes);
        }
    }
}

impl ListView {
    /// A folder's walked size for one row; a new listing forgets the last one's numbering.
    pub fn folder_size(&mut self, listing: usize, row: usize, size: Size) {
        if listing != self.walked_listing {
            self.walked.clear();
            self.walked_listing = listing;
        }
        if self.walked.insert(row, size) != Some(size) {
            self.walked_revision += 1;
        }
    }

    /// What a cached row's clip mark and walked size were resolved against in this listing.
    pub fn mark_revision(&self, listing: usize) -> crate::row::cache::Revision {
        (self.clip.revision, self.walked_revision, listing)
    }

    pub fn walked_for(&self, listing: usize, row: usize) -> Option<Size> {
        (listing == self.walked_listing)
            .then(|| self.walked.get(&row).copied())
            .flatten()
    }
}
