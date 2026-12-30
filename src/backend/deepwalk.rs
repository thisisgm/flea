// One look at everything in a tree, children before their folder, through the held descriptors deeptree.rs keeps.
use super::super::{held_path, open_dir};
use super::Chain;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io;
use std::path::Path;

// `named` is the path a person knows and `at` reaches the same entry through a held descriptor, so no depth is too long to open.
pub(crate) type See<'a> = &'a mut dyn FnMut(&Path, &Path, &Metadata) -> io::Result<()>;

pub(crate) fn walk(root: &Path, see: See) -> io::Result<()> {
    walk_open(root, open_dir, &mut || Ok(()), see)
}

// `found` hears of every entry below the root as its folder is read, before the name of one is kept for later, so a limit there
// bounds the names of a folder with any number of folders in it.
pub(crate) fn walk_found(root: &Path, found: &mut dyn FnMut() -> io::Result<()>, see: See) -> io::Result<()> {
    walk_open(root, open_dir, found, see)
}

pub(super) fn walk_open(
    root: &Path,
    open: impl FnMut(&Path) -> io::Result<File>,
    found: &mut dyn FnMut() -> io::Result<()>,
    mut see: See,
) -> io::Result<()> {
    let meta = root.symlink_metadata()?;
    if !meta.is_dir() {
        return see(root, root, &meta);
    }
    descend(
        root,
        &mut see,
        open,
        |see, dir, named| look(dir, named, found, *see),
        |see, parent, name, named| seen(&held_path(parent).join(name), named, *see),
    )?;
    see(root, root, &meta)
}

// Walks one directory tree children-first through `Chain`, sharing the loop between walk and removal.
pub(super) fn descend<S>(
    root: &Path,
    state: &mut S,
    mut open: impl FnMut(&Path) -> io::Result<File>,
    mut enter: impl FnMut(&mut S, &File, &Path) -> io::Result<Vec<OsString>>,
    mut leave: impl FnMut(&mut S, &File, &OsStr, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut named = root.to_path_buf();
    let mut chain = Chain::new(open(root)?);
    let mut pending = vec![enter(state, chain.top(), &named)?];
    while let Some(folders) = pending.last_mut() {
        if let Some(name) = folders.pop() {
            match open(&held_path(chain.top()).join(&name)) {
                Ok(dir) => {
                    chain.push_open(&name, dir)?;
                    named.push(&name);
                    pending.push(enter(state, chain.top(), &named)?);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            continue;
        }
        pending.pop();
        let Some(name) = chain.top_name().map(OsStr::to_os_string) else {
            break;
        };
        chain.pop()?;
        leave(state, chain.top(), &name, &named)?;
        named.pop();
    }
    Ok(())
}

// Shows everything in the folder that is not a folder and answers the folders, which the walk enters next.
fn look(dir: &File, named: &Path, found: &mut dyn FnMut() -> io::Result<()>, see: See) -> io::Result<Vec<OsString>> {
    let at = held_path(dir);
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(&at)? {
        let entry = entry?;
        found()?;
        let name = entry.file_name();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => folders.push(name),
            Ok(_) => seen(&at.join(&name), &named.join(&name), see)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(folders)
}

// An entry that went meanwhile is nothing to look at.
fn seen(at: &Path, named: &Path, see: See) -> io::Result<()> {
    match at.symlink_metadata() {
        Ok(meta) => see(named, at, &meta),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
