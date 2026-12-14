use super::{gvfs_class, magic_is_network, read_link, resolve_in};
use crate::backend::{fsinfo, mountinfo, netfs};
use std::{
    io,
    path::{Path, PathBuf},
};

fn mount_table() -> io::Result<String> {
    std::fs::read_to_string("/proc/self/mountinfo")
}

// None is unknown and keeps polling. Only confirmed local Some("") can park.
pub(in crate::backend) fn watch_class(path: &Path) -> Option<&'static str> {
    class_with(path, mount_table)
}

pub(in crate::backend) fn class_with(
    path: &Path,
    table: impl FnOnce() -> io::Result<String>,
) -> Option<&'static str> {
    classify_with_probes(path, table, read_link, fsinfo::magic_of)
}

fn classify_with_probes(
    path: &Path,
    table: impl FnOnce() -> io::Result<String>,
    read_link: impl Fn(&Path) -> io::Result<PathBuf>,
    magic_of: impl FnOnce(&Path) -> Option<i64>,
) -> Option<&'static str> {
    if let Some(class) = gvfs_class(path) {
        return Some(class);
    }
    let body = table().ok()?;
    let path = resolve_in(path, &body, read_link)?;
    if let Some(class) = gvfs_class(&path) {
        return Some(class);
    }
    let kind = mountinfo::mount_type_in(&path, &body)?;
    if netfs::inotify_blind(&kind) || magic_is_network(magic_of(&path)?) {
        return Some("network");
    }
    Some("")
}

#[cfg(test)]
#[path = "extclass_watch_tests.rs"]
mod tests;
