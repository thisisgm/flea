// Read one checked folder into a caller-owned buffer and queue only directories.
use super::{folder_name, same_device, stat, Folders, Identity, Stop, Walk};
use crate::backend::scan::raw::dirent;
use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
use std::path::Path;

// Read each non-dot entry in `dir` via getdents64; returns false on I/O, parse, stop, or visitor abort.
pub(in crate::backend) fn for_each_entry(
    dir: &File,
    buf: &mut [u8],
    stop: Stop<'_>,
    visit: impl FnMut(&CStr) -> bool,
) -> bool {
    if stop.requested() {
        return false;
    }
    let Some(readable) = stat::readable(dir) else {
        return false;
    };
    for_each_held(&readable, buf, stop, visit)
}

// The same read through a descriptor the caller opened for reading, so a share is not asked to open the folder twice.
pub(in crate::backend) fn for_each_held(
    readable: &File,
    buf: &mut [u8],
    stop: Stop<'_>,
    mut visit: impl FnMut(&CStr) -> bool,
) -> bool {
    loop {
        // SAFETY: the output buffer is writable for the supplied length and the fd is live.
        let read = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                readable.as_raw_fd(),
                buf.as_mut_ptr(),
                buf.len(),
            )
        };
        if read <= 0 {
            if read < 0 {
                return match std::io::Error::last_os_error().raw_os_error() {
                    Some(libc::EINTR) => continue,
                    Some(libc::ENOENT) => true,
                    _ => false,
                };
            }
            return true;
        }
        let mut records = &buf[..read as usize];
        while !records.is_empty() {
            let Some((len, _, name)) = dirent(records) else {
                return false;
            };
            let removed = records[..8] == [0; 8];
            records = &records[len..];
            if removed || matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            if stop.requested() || !visit(name) {
                return false;
            }
        }
        if stop.requested() {
            return false;
        }
    }
}

pub(super) fn list_into(
    dir: &File,
    identity: Identity,
    self_bytes: u64,
    path: &Path,
    walk: &mut Walk<'_, '_>,
    folders: &mut Folders,
    buf: &mut [u8],
) {
    if let Some(pin) = walk.pin {
        pin.enter(dir, identity);
    }
    if let Some(arm) = walk.arm {
        let mut held = [0; 32];
        let held = stat::held(dir, true, &mut held);
        arm(path, Path::new(OsStr::from_bytes(held.to_bytes())));
    }
    if let Some(entering) = walk.progress.as_ref().and_then(|p| p.entering) {
        entering(path);
    }
    let progress_every = if walk.progress.as_ref().is_some_and(|p| p.every.is_zero()) {
        1u64
    } else {
        32u64
    };
    let mut files_bytes = 0u64;
    let complete = for_each_entry(dir, buf, walk.stop, |name| {
        files_bytes += count_entry(dir, path, name, walk, folders);
        if walk.progress.is_some() && walk.tally.items.is_multiple_of(progress_every) {
            walk.report();
        }
        true
    });
    if !complete {
        walk.tally.partial = true;
        return;
    }
    if !walk.tally.partial
        && let Some(pin) = walk.pin
        && pin.recording()
    {
        let children: Vec<_> = folders
            .entries
            .iter()
            .map(|folder| (folder_name(&folders.names, folder), folder.identity.1))
            .collect();
        pin.leave(identity, self_bytes, files_bytes, &children);
    }
    if walk.progress.is_some() {
        walk.report();
    }
}

fn count_entry(
    dir: &File,
    path: &Path,
    name: &CStr,
    walk: &mut Walk<'_, '_>,
    folders: &mut Folders,
) -> u64 {
    let named = walk
        .dev_of
        .map(|_| path.join(OsStr::from_bytes(name.to_bytes())));
    let known_dev = walk
        .dev_of
        .zip(named.as_deref())
        .and_then(|(lookup, name)| lookup(name));
    let crossing = known_dev.is_some_and(|device| !same_device(walk.start_dev, device));
    let entering = walk
        .progress
        .as_ref()
        .and_then(|p| p.entering)
        .filter(|_| crossing);
    if let Some((entering, named)) = entering.zip(named.as_deref()) {
        entering(named);
    }
    let stat = stat::child(dir, name, walk.sync);
    if let Some(entering) = entering {
        entering(path);
    }
    let Some(meta) = stat else {
        walk.tally.partial = true;
        return 0;
    };
    walk.count(meta.size);
    if meta.is_file() && meta.nlink > 1 {
        if let Some(pin) = walk.pin {
            pin.saw_link();
        }
        walk.links
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .saw_link(&meta);
    }
    let child_dev = known_dev.unwrap_or(meta.dev);
    let same_mount = walk
        .start_mount
        .zip(meta.mount)
        .is_none_or(|(start, child)| start == child);
    if meta.is_dir() && !meta.automount && same_device(walk.start_dev, child_dev) && same_mount {
        folders.push(name, meta.identity(), meta.size);
        0
    } else {
        meta.size
    }
}
