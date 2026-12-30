// A symlink is copied as a symlink and never followed, matching cp -a and every file manager in the parity audit.
use super::{landed, touch, At, Progress};
use crate::backend::iomount;
use crate::backend::unheld::{self, Kind};
use crate::error::{from_io, FleaError};
use crate::mount_fields::unescape_path;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Component, Path, PathBuf};

pub(super) fn copy_symlink_at(src: At, dst: At, p: &mut Progress) -> Result<(), FleaError> {
    let target = std::fs::read_link(src.at)
        .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
    unheld::fault(dst.named, Kind::Link)
        .and_then(|()| symlink(&target, dst.at))
        .map_err(|e| unheld::refused(Kind::Link, &e, dst, p.tree.is_some().then_some(src.at)))?;
    crate::backend::tags::copy_tags(src.at, dst.at);
    #[cfg(test)]
    if let Some(hook) = AFTER_LINK.with(|slot| slot.take()) {
        hook(dst.at);
    }
    landed::made(p, dst, |meta| holds(dst.at, meta, target.as_os_str()))?;
    if let Some(parent) = dst.named.parent() {
        touch(p, parent);
    }
    Ok(())
}

// What a look at a link that was just made says.
#[derive(Debug, PartialEq)]
pub(super) enum Seen {
    Ours,
    // An sshfs drive does not show enough to tell this link from another one of the same length. The copy counts, and nothing
    // is ever removed on the strength of it.
    Hidden,
    Replaced,
}

// Whether `at`, just seen as `meta`, is a link made with `target`. The bytes are compared, since a path comparison takes
// "file" and "file/" for one target. An sshfs drive can refuse to show a target that leads out of it, or show another one,
// and then the length it reports for the link still is the stored target's. No other drive does that.
pub(super) fn holds(at: &Path, meta: &Metadata, target: &OsStr) -> Seen {
    if !meta.is_symlink() {
        return Seen::Replaced;
    }
    let shown = std::fs::read_link(at);
    if shown.as_ref().is_ok_and(|shown| shown.as_os_str() == target) {
        return Seen::Ours;
    }
    if meta.len() != target.len() as u64 {
        return Seen::Replaced;
    }
    let Some((link, source)) = on_sshfs(at) else { return Seen::Replaced };
    let to = Path::new(target);
    match shown {
        Ok(shown) => rewritten(&link, &source, target.as_bytes(), shown.as_os_str().as_bytes()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied
            && (to.is_absolute() || to.components().any(|part| part == Component::ParentDir)) => Seen::Hidden,
        Err(_) => Seen::Replaced,
    }
}

// The link's place below the root of its sshfs drive, and what that drive serves.
fn on_sshfs(at: &Path) -> Option<(PathBuf, PathBuf)> {
    let mounts = iomount::mount_table().ok()?;
    // The folder is reached through its descriptor, and the drive counts the way from its real name.
    let folder = at.parent()?.canonicalize().ok()?;
    let mount = mounts.enclosing_spelled(&folder)?;
    if !mount.fstype().eq_ignore_ascii_case("fuse.sshfs") {
        return None;
    }
    let link = folder.strip_prefix(mount.mount()).ok()?.join(at.file_name()?);
    Some((link, unescape_path(mount.source()).to_path_buf()))
}

// sshfs with transform_symlinks shows an absolute target as the way from the link to the same place on the drive. With the
// length, that way tells the target, unless the served folder is not known or the target can be spelled in two ways.
fn rewritten(link: &Path, source: &Path, target: &[u8], shown: &[u8]) -> Seen {
    if !target.starts_with(b"/") || shown.starts_with(b"/") {
        return Seen::Replaced;
    }
    if let Some(base) = served(source).filter(|base| !loose(base) && !loose(target)) {
        return match way_to(link, base, target) {
            // A relative target of this very length would be shown just as it is.
            Some(way) if way == shown && way.len() == target.len() => Seen::Hidden,
            Some(way) if way == shown => Seen::Ours,
            _ => Seen::Replaced,
        };
    }
    let mut down = shown;
    while let Some(rest) = down.strip_prefix(b"../") {
        down = rest;
    }
    let ends = down.is_empty() || down == b"." || target.strip_suffix(down).is_some_and(|up| up.ends_with(b"/"));
    if ends { Seen::Hidden } else { Seen::Replaced }
}

// Whether a path has slashes that another spelling of it can do without.
fn loose(path: &[u8]) -> bool {
    path.ends_with(b"/") || path.windows(2).any(|pair| pair == b"//")
}

// Sample input: "me@nas:/srv/files" serves /srv/files, and "me@nas:files" does not say where that is.
fn served(source: &Path) -> Option<&[u8]> {
    let source = source.as_os_str().as_bytes();
    let colon = source.windows(2).position(|pair| pair == b":/")?;
    let base = &source[colon + 1..];
    Some(base.strip_suffix(b"/").unwrap_or(base))
}

// The way as sshfs spells it, or None for a target outside the served folder. The link's own name is not a step on the way.
fn way_to(link: &Path, base: &[u8], target: &[u8]) -> Option<Vec<u8>> {
    let below = target.strip_prefix(base)?;
    let below = if below.is_empty() { below } else { below.strip_prefix(b"/")? };
    let parts: Vec<&[u8]> = below.split(|byte| *byte == b'/').collect();
    let shared = link.components().zip(&parts).take_while(|(step, part)| step.as_os_str().as_bytes() == **part).count();
    let up = link.components().count().checked_sub(shared + 1)?;
    let mut way = b"../".repeat(up);
    way.extend(parts[shared..].join(&b'/'));
    if way.is_empty() {
        way.push(b'.');
    }
    Some(way)
}

#[cfg(test)]
type Made = Box<dyn FnOnce(&Path)>;

#[cfg(test)]
thread_local! {
    static AFTER_LINK: std::cell::Cell<Option<Made>> = const { std::cell::Cell::new(None) };
}

// Runs once on this thread, between the next copied link and the first look at it.
#[cfg(test)]
pub(crate) fn test_after_link(hook: impl FnOnce(&Path) + 'static) {
    AFTER_LINK.with(|slot| slot.set(Some(Box::new(hook))));
}

#[cfg(test)]
#[path = "copylink_tests.rs"]
mod tests;
