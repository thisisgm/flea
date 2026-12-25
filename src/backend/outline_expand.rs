//! Draws the folders open in place into the listing that holds them.
use super::{append, open_paths, watch_refused, Opened};
use crate::backend::{
    dirsize::SortSizes,
    iomount::{list_open, Ask, ListOut},
    listing::Listing,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

// The folders one request holds open, with the parents that decide which listings have any to draw.
pub(in crate::backend) struct OpenPaths {
    paths: HashSet<PathBuf>,
    parents: HashSet<PathBuf>,
}

impl OpenPaths {
    pub(in crate::backend) fn from_line(line: &str) -> Self {
        let paths: HashSet<PathBuf> = open_paths(line).into_iter().collect();
        let parents = paths.iter().filter_map(|path| path.parent());
        Self {
            parents: parents.map(Path::to_path_buf).collect(),
            paths,
        }
    }
}

// Draws every folder open under base into the listing it was read as, in one numbering.
pub(in crate::backend) fn expand(done: &mut ListOut, base: &Path, ask: &Arc<Ask>) {
    // The session remembers folders open elsewhere, and a listing holding none of them is left as it was read.
    if !ask.open.parents.contains(base) {
        return;
    }
    let own = std::mem::replace(&mut done.listing, Listing::new());
    let sizes = std::mem::take(&mut done.sized);
    done.listing.base_dev = own.base_dev;
    done.listing.base_ino = own.base_ino;
    let mut drawing = Drawing {
        carry_sizes: !sizes.is_empty(),
        done,
        ask,
    };
    drawing.folder(&own, &sizes, base, "");
}

// Every row lands once under its full name, however deep its folder sits.
struct Drawing<'a> {
    done: &'a mut ListOut,
    carry_sizes: bool,
    ask: &'a Arc<Ask>,
}

impl Drawing<'_> {
    fn row(&mut self, from: &Listing, sizes: &SortSizes, index: usize, prefix: &str) -> bool {
        if append(&mut self.done.listing, from, index, prefix).is_none() {
            return false;
        }
        if self.carry_sizes {
            self.done.sized.push(sizes.get(index).copied().flatten());
        }
        true
    }

    fn folder(&mut self, from: &Listing, sizes: &SortSizes, base: &Path, prefix: &str) {
        let open = &self.ask.open;
        let any = open.parents.contains(base);
        for index in 0..from.len() {
            if !self.row(from, sizes, index, prefix) || !any || !from.is_dir(index) {
                continue;
            }
            let path = from.path(base, index);
            if open.paths.contains(&path) {
                self.child(&path, format!("{prefix}{}", from.name(index)));
            }
        }
    }

    fn child(&mut self, path: &Path, name: String) {
        let (child, drawn) = match list_open(path, self.ask) {
            Ok(read) => read,
            // A folder that cannot be read stays closed; the listed folder and its other open folders still land.
            Err(error) => {
                let _ = self
                    .ask
                    .loop_tx
                    .send(crate::backend::events::Event::AbandonWatch(error.watch_wd));
                eprintln!("flea: {} stays closed: {}", path.display(), error.error.msg);
                return;
            }
        };
        self.done.read_ms += child.read_ms;
        self.done.sort_ms += child.sort_ms;
        if watch_refused(self.ask.fd, child.watch_wd) {
            eprintln!(
                "flea: {} will not follow outside changes, inotify refused a watch on it",
                path.display()
            );
        }
        let prefix = format!("{name}/");
        let identity = (child.listing.base_ino).map(|ino| (child.listing.base_dev, ino));
        let out = &mut self.done.listing;
        out.outline_open.insert(
            name,
            Opened {
                writable: child.writable,
                identity,
            },
        );
        out.outline_watches.push(child.watch_wd);
        if !drawn {
            return self.folder(&child.listing, &child.sized, path, &prefix);
        }
        out.outline_watches
            .extend(child.listing.outline_watches.iter().copied());
        for (name, opened) in &child.listing.outline_open {
            out.outline_open.insert(format!("{prefix}{name}"), *opened);
        }
        for index in 0..child.listing.len() {
            self.row(&child.listing, &child.sized, index, &prefix);
        }
    }
}

#[cfg(test)]
#[path = "outline_expand_tests.rs"]
mod tests;
