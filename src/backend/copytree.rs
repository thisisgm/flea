// A tree copied from a stack on the heap, so neither stack nor descriptors grow with its depth; see deeptree.rs.
use super::deep::{self, Chain};
use super::regular::TreeFile;
use super::space::{Learned, SourceFs};
use super::{
    cancel_err, cancelled, clear_folder, copy_file_with, drop_folder, held_path, keep_learned, keep_mtime, mode_for_source,
    mtp, open_dir, stamps, take_learned, touch, At, Progress,
};
use crate::backend::copystage::Folder;
use crate::backend::unheld::{self, Kind};
use crate::error::{from_io, FleaError};
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

// What is left to copy in one folder: streamed while its descriptors are held, listed once they are let go.
enum Entries {
    Open(std::fs::ReadDir),
    Listed(std::vec::IntoIter<io::Result<(OsString, bool)>>),
}

impl Entries {
    // The name and whether the listing already calls it a regular file, which skips the lstat.
    fn next(&mut self) -> Option<io::Result<(OsString, bool)>> {
        match self {
            Entries::Open(read) => read.next().map(|entry| {
                entry.map(|e| {
                    (
                        e.file_name(),
                        e.file_type().map(|t| t.is_file()).unwrap_or(false),
                    )
                })
            }),
            Entries::Listed(rest) => rest.next(),
        }
    }

    // Its descriptor is about to go, so the rest of the listing is read now; a read error waits at its place.
    fn list(&mut self) {
        if let Entries::Open(_) = self {
            let mut rest = Vec::new();
            while let Some(entry) = self.next() {
                let failed = entry.is_err();
                rest.push(entry);
                if failed {
                    break;
                }
            }
            *self = Entries::Listed(rest.into_iter());
        }
    }
}

// One folder below the top of the copy: what is left to read and the mode it takes once its children landed.
struct Level {
    entries: Entries,
    keep: Option<u32>,
    source_fs: Option<SourceFs>,
    dest_dev: Option<u64>,
}

struct Walk {
    from: Chain,
    into: Chain,
    src: PathBuf,
    dst: PathBuf,
    top: Level,
    levels: Vec<Level>,
    buffer: Vec<u8>,
    learned: Learned,
}

#[cfg(test)]
type BeforeFolderOpen = Box<dyn FnOnce(&Path)>;

#[cfg(test)]
thread_local! {
    static BEFORE_FOLDER_OPEN: std::cell::Cell<Option<BeforeFolderOpen>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn test_before_folder_open(hook: impl FnOnce(&Path) + 'static) {
    BEFORE_FOLDER_OPEN.with(|slot| slot.set(Some(Box::new(hook))));
}

pub(super) fn copy_dir_at(
    src: At,
    dst: At,
    p: &mut Progress,
    inside: bool,
) -> Result<(), FleaError> {
    // Issue 110: a child is reached through held descriptors, or past the window through ".." checked by identity, so a parent renamed aside cannot redirect the tree.
    let from = open_dir(src.at).map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
    stamps::opened(&from);
    // A cancel takes back only what the records name, so a tree always keeps them, unless a merge around it could not.
    if (p.for_move || p.tree.is_none()) && p.manifest.is_none() {
        p.manifest = crate::backend::copymanifest::writer_for(src.named, dst.named);
    }
    // A move removes every folder's contents once the copy lands, so a folder that cannot give them up fails now.
    if p.for_move {
        writable(&from, src.named)?;
    }
    // Issue 109: a folder is created with no bit the source lacks plus the owner's three this run writes with, and takes its exact mode at the end.
    let (keep, source_fs) = folder_mode(&from, None);
    // A native MTP upload addresses the final folder by URI, so its folder must exist under that name.
    let native_mtp = mtp::uses_gio(src.named, dst.named);
    let in_place = inside || native_mtp || mtp::gvfs_route(src.named, dst.named) == Some(mtp::GvfsRoute::Upload);
    let folder = unheld::fault(dst.named, Kind::Entry)
        .and_then(|()| Folder::create(dst.at, keep.unwrap_or(0o700) | 0o700, in_place))
        .map_err(|e| unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at)))?;
    #[cfg(test)]
    if let Some(hook) = BEFORE_FOLDER_OPEN.with(|slot| slot.take()) {
        hook(folder.at());
    }
    let into = open_dir(folder.at()).map_err(|e| {
        let error = from_io("copy", &dst.named.to_string_lossy(), &e);
        if folder.staged() {
            if let Err(e) = std::fs::remove_dir(folder.at())
                && e.kind() != io::ErrorKind::NotFound
                && let Some(leaf) = folder.at().file_name()
            {
                return super::left_partial(p, &dst.named.with_file_name(leaf), error);
            }
        } else {
            // The destination can belong to another writer by the time the open fails.
            p.note_unverified_remnant();
        }
        error
    })?;
    super::super::tags::copy_tags(src.at, folder.at());
    record_folder(p, dst.named, &into);
    // Set once at the top of the tree, so a directory inside it goes on counting rather than starting again.
    if p.tree.is_none() {
        p.tree = Some(0);
    }
    let entries = std::fs::read_dir(held_path(&from))
        .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e));
    // Only the top folder is ever staged: everything below it lands inside the hidden sibling, or in place where the drive writes in place.
    let (from, into, r) = match entries {
        Ok(entries) => {
            let dest_dev = into.metadata().ok().map(|m| m.dev());
            let mut walk = Walk {
                from: Chain::new(from),
                into: Chain::new(into),
                src: src.named.to_path_buf(),
                dst: dst.named.to_path_buf(),
                top: Level {
                    entries: Entries::Open(entries),
                    keep: None,
                    source_fs,
                    dest_dev,
                },
                levels: Vec::new(),
                buffer: Vec::new(),
                learned: take_learned(p),
            };
            let r = walk.run(p);
            keep_learned(p, walk.learned);
            (walk.from.into_base(), walk.into.into_base(), r)
        }
        Err(e) => (from, into, Err(e)),
    };
    if let Err(e) = r {
        if folder.staged() {
            return Err(drop_folder(p, dst, &folder, &into, e));
        }
        // A failed MTP tree can contain an unverified upload target, so leave it out of recursive cleanup and undo.
        if native_mtp {
            p.note_unverified_remnant();
            return Err(e);
        }
        if cancelled(p) && !p.unverified_remnant() {
            // A half-copied tree goes with the cancel, gated on the flag not the message. One that holds an item which can be
            // another program's stays, and only its records say what Undo takes.
            p.partial = (!clear_folder(p, dst.named, dst.at)).then(|| dst.named.to_path_buf());
            if p.partial.is_some() {
                // Still there, so the journal is told which folder it is and where.
                super::remember_root(p, &into);
            } else if let Some(durability) = p.durability.as_mut() {
                durability.forget_tree(dst.named);
            }
        } else {
            super::mark_newest(p, dst.at, &into);
            super::remember_root(p, &into);
            // Any other failure may be transient, so what was copied stays and the journal records the tree as its one partial.
            p.partial = Some(dst.named.to_path_buf());
        }
        super::root::want_records(p);
        return Err(e);
    }
    settle(&from, &into, keep);
    let settled = super::root::settled(&into);
    if let Err(e) = folder.publish(dst.at) {
        let refused = unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at));
        return Err(drop_folder(p, dst, &folder, &into, refused));
    }
    super::root::remember_published(p, (&into, dst.named), settled, folder.staged());
    touch(p, dst.named);
    if let Some(parent) = dst.named.parent() {
        touch(p, parent);
    }
    Ok(())
}

impl Walk {
    fn run(&mut self, p: &mut Progress) -> Result<(), FleaError> {
        let rename_fat = p.durability.as_ref().is_some_and(|d| d.rename_fat);
        loop {
            if cancelled(p) {
                return Err(cancel_err(&self.dst));
            }
            let next = self.top.entries.next();
            let Some(next) = next else {
                if self.levels.is_empty() {
                    return Ok(());
                }
                self.leave(p)?;
                continue;
            };
            let (name, is_file) =
                next.map_err(|e| from_io("copy", &self.src.to_string_lossy(), &e))?;
            // The card's Rename answer reaches every level, so a name the drive refuses lands under the name it gives a top-level one.
            let landed = crate::backend::fatnames::inside_leaf(&name, rename_fat);
            let (from_at, into_at) = (
                held_path(self.from.top()).join(&name),
                held_path(self.into.top()).join(&landed),
            );
            self.src.push(&name);
            self.dst.push(&landed);
            let (from_named, into_named) = (self.src.clone(), self.dst.clone());
            let (src, dst) = (
                At {
                    at: &from_at,
                    named: &from_named,
                },
                At {
                    at: &into_at,
                    named: &into_named,
                },
            );
            let outcome = if is_file {
                // The total is unused inside a tree: p.tree is Some here.
                self.copy_file(src, dst, p)
            } else {
                match src.at.symlink_metadata() {
                    Ok(meta) if meta.is_dir() => match self.enter(src, dst, &name, &landed, p) {
                        // The new level is the top now, and the two names stay pushed until it is left.
                        Ok(()) => continue,
                        Err(e) => Err(e),
                    },
                    Ok(meta) if meta.is_file() => self.copy_file(src, dst, p),
                    Ok(_) => super::copy_at(src, dst, p, true),
                    Err(e) => Err(from_io("copy", &src.named.to_string_lossy(), &e)),
                }
            };
            self.src.pop();
            self.dst.pop();
            // An item the drive cannot hold is named and skipped, so one link or one FAT name never ends a tree.
            match outcome {
                Err(e) if e.where_ == unheld::UNHELD => unheld::note(e),
                Err(e) => return Err(e),
                Ok(()) => p.copied_entries += 1,
            }
        }
    }

    fn copy_file(&mut self, src: At, dst: At, p: &mut Progress) -> Result<(), FleaError> {
        copy_file_with(
            src,
            dst,
            0,
            p,
            true,
            TreeFile {
                buffer: &mut self.buffer,
                learned: &mut self.learned,
                source: self.top.source_fs,
                dest_dev: self.top.dest_dev,
            },
        )
    }

    // The same steps the top folder takes, in place, since the top folder already hides everything below it.
    fn enter(
        &mut self,
        src: At,
        dst: At,
        name: &OsString,
        landed: &OsString,
        p: &mut Progress,
    ) -> Result<(), FleaError> {
        let from =
            open_dir(src.at).map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
        if let Ok(meta) = from.metadata() {
            stamps::note(src.named, &meta);
        }
        if p.for_move {
            writable(&from, src.named)?;
        }
        let (keep, source_fs) = folder_mode(&from, self.top.source_fs);
        let folder = unheld::fault(dst.named, Kind::Entry)
            .and_then(|()| Folder::create(dst.at, keep.unwrap_or(0o700) | 0o700, true))
            .map_err(|e| unheld::refused(Kind::Entry, &e, dst, Some(src.at)))?;
        let into =
            open_dir(folder.at()).map_err(|e| from_io("copy", &dst.named.to_string_lossy(), &e))?;
        let dest_dev = into.metadata().ok().map(|m| m.dev());
        super::super::tags::copy_tags(src.at, folder.at());
        record_folder(p, dst.named, &into);
        let entries = std::fs::read_dir(held_path(&from))
            .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
        let held = |e: io::Error| from_io("copy", &src.named.to_string_lossy(), &e);
        let let_go = self.from.push_open(name, from).map_err(held)?;
        self.into.push_open(landed, into).map_err(held)?;
        // Both chains let the same level go; that folder's listing is read now, since its descriptor goes with it.
        if let Some(level) = let_go {
            self.levels[level + 1].entries.list();
        }
        let parent = std::mem::replace(
            &mut self.top,
            Level {
                entries: Entries::Open(entries),
                keep,
                source_fs,
                dest_dev,
            },
        );
        self.levels.push(parent);
        Ok(())
    }

    // A finished folder takes its mode and mtime, and the walk climbs back to its parent through "..".
    fn leave(&mut self, p: &mut Progress) -> Result<(), FleaError> {
        let Some(parent) = self.levels.pop() else {
            return Err(from_io(
                "copy",
                &self.src.to_string_lossy(),
                &io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the copy walk has no parent folder",
                ),
            ));
        };
        let level = std::mem::replace(&mut self.top, parent);
        // The climb goes first, so a copy that takes a mode without the owner's search bit still lets ".." through.
        let climbed = self
            .from
            .pop()
            .and_then(|from| Ok((from, self.into.pop()?)));
        let (from, into) = climbed.map_err(|e| from_io("copy", &self.src.to_string_lossy(), &e))?;
        settle(&from, &into, level.keep);
        touch(p, &self.dst);
        if let Some(parent) = self.dst.parent() {
            touch(p, parent);
        }
        self.src.pop();
        self.dst.pop();
        Ok(())
    }
}

fn folder_mode(dir: &File, parent: Option<SourceFs>) -> (Option<u32>, Option<SourceFs>) {
    let Ok(meta) = dir.metadata() else {
        return (None, None);
    };
    let fs = SourceFs::read(dir, meta.dev(), parent);
    // A folder can hold links alone, so its files are not the ones to tell which share a move is on.
    stamps::reads(fs.magic(), meta.dev());
    (
        Some(mode_for_source(fs.magic(), meta.mode(), true)),
        Some(fs),
    )
}

// Last, so a folder still being written stays writable; a destination that refuses the mode keeps the widened one, since every byte landed.
fn settle(from: &File, into: &File, keep: Option<u32>) {
    if let Some(mode) = keep {
        let _ = std::fs::set_permissions(held_path(into), std::fs::Permissions::from_mode(mode));
    }
    // The directory carries the source mtime too, after its children landed inside it.
    if let Ok(meta) = from.metadata() {
        keep_mtime(into, &meta);
    }
}

fn record_folder(p: &mut Progress, named: &Path, into: &File) {
    p.copied_entries += 1;
    if let Some(writer) = p.manifest.as_mut() {
        match into.metadata() {
            Ok(meta) => writer.record(named, &meta),
            Err(_) => writer.overflow(),
        }
    }
}

// A folder whose entries this process may not remove keeps a move from starting on it.
fn writable(dir: &File, named: &Path) -> Result<(), FleaError> {
    deep::writable(&held_path(dir)).map_err(|e| from_io("move", &named.to_string_lossy(), &e))
}
