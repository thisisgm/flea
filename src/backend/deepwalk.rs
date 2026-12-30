// One look at everything in a tree, children before their folder, through the held descriptors deeptree.rs keeps.
use super::super::{held_path, open_dir};
use super::Chain;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// `named` is the path a person knows and `at` reaches the same entry through a held descriptor, so no depth is too long to open.
pub(crate) type See<'a> = &'a mut dyn FnMut(&Path, &Path, &Metadata) -> io::Result<()>;

pub(crate) fn walk(root: &Path, see: See) -> io::Result<()> {
    walk_open(root, open_dir, &mut || Ok(()), see)
}

// How many items a tree may hold, its root among them, and the cancel that ends the look at it.
pub(crate) type Most<'a> = (usize, &'a AtomicBool);

// Whether the tree holds exactly `most` items, each of them seen. The look ends at the first name too many, which is counted as its
// folder is read and before it is kept for later, so a folder with any number of folders in it costs no more than that.
pub(crate) fn walk_exact(root: &Path, most: Most, see: See) -> io::Result<bool> {
    exact(root, open_dir, most, see)
}

pub(super) fn exact(root: &Path, open: impl FnMut(&Path) -> io::Result<File>, (most, cancel): Most, see: See) -> io::Result<bool> {
    let (mut named, mut found, mut over) = (1, 0, false);
    let stopped = || if cancel.load(Ordering::Relaxed) { Err(io::Error::other(CANCELLED)) } else { Ok(()) };
    let walked = walk_open(root, open, &mut || {
        stopped()?;
        named += 1;
        over = named > most;
        if over { Err(io::ErrorKind::Interrupted.into()) } else { Ok(()) }
    }, &mut |named, at, meta| {
        found += 1;
        stopped()?;
        see(named, at, meta)
    });
    match walked {
        Err(_) if over => Ok(false),
        walked => walked.map(|()| found == most),
    }
}

const CANCELLED: &str = "cancelled";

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
        #[cfg(test)]
        if let Some(probe) = DISCOVER.with(|slot| slot.take()) {
            probe();
            DISCOVER.with(|slot| slot.set(Some(probe)));
        }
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

#[cfg(test)]
thread_local! {
    static DISCOVER: std::cell::Cell<Option<Box<dyn Fn()>>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn count_discovery<T>(probe: impl Fn() + 'static, run: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            DISCOVER.with(|slot| slot.take());
        }
    }
    DISCOVER.with(|slot| slot.set(Some(Box::new(probe))));
    let _reset = Reset;
    run()
}
