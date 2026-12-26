use super::{gvfs_class, magic_is_network, read_link, resolve_in};
use crate::backend::{fsinfo, mountinfo, netfs, watchpoll::path_watch::PathWatch};
use std::{
    io,
    path::{Path, PathBuf},
};

fn mount_table() -> io::Result<String> {
    std::fs::read_to_string("/proc/self/mountinfo")
}

// None is unknown and keeps polling. Only confirmed local Some("") can park.
pub(in crate::backend) fn watch_class(
    path: &Path,
    watch: &mut Option<PathWatch>,
) -> Option<&'static str> {
    class_with_paths(path, mount_table, watch)
}

#[cfg(test)]
pub(in crate::backend) fn class_with(
    path: &Path,
    table: impl FnOnce() -> io::Result<String>,
) -> Option<&'static str> {
    classify_with_probes(
        path,
        table,
        |component, _| read_link(component),
        fsinfo::magic_of,
    )
}

pub(in crate::backend) fn class_with_paths(
    path: &Path,
    table: impl FnOnce() -> io::Result<String>,
    watch: &mut Option<PathWatch>,
) -> Option<&'static str> {
    let path = std::path::absolute(path).ok()?;
    *watch = PathWatch::open().ok();
    let class = classify_with_probes(
        &path,
        table,
        |component, body| {
            // Arm each parent before readlink, so replacements during classification stay queued.
            if watch.as_mut().is_some_and(|watch| {
                // Successful inotify registration on a shared parent can miss host changes.
                let reliable = component
                    .parent()
                    .and_then(|parent| mountinfo::mount_entry_raw(parent, body))
                    .is_some_and(|entry| !netfs::inotify_blind(&entry.fstype));
                !reliable || watch.arm_component(component).is_err()
            }) {
                *watch = None;
            }
            read_link(component)
        },
        fsinfo::magic_of,
    );
    if class != Some("") {
        *watch = None;
    }
    class
}

fn classify_with_probes(
    path: &Path,
    table: impl FnOnce() -> io::Result<String>,
    mut read_link: impl FnMut(&Path, &str) -> io::Result<PathBuf>,
    magic_of: impl FnOnce(&Path) -> Option<i64>,
) -> Option<&'static str> {
    if let Some(class) = gvfs_class(path) {
        return Some(class);
    }
    let body = table().ok()?;
    let path = resolve_in(path, &body, |component| read_link(component, &body))?;
    if let Some(class) = gvfs_class(&path) {
        return Some(class);
    }
    let kind = mountinfo::mount_entry_raw(&path, &body)?.fstype;
    if netfs::inotify_blind(&kind) || magic_is_network(magic_of(&path)?) {
        return Some("network");
    }
    Some("")
}

#[cfg(test)]
#[path = "extclass_watch_tests.rs"]
mod tests;
