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

// Whether `at`, just seen as `meta`, is a link made with `target`. The bytes are compared, since a path comparison takes
// "file" and "file/" for one target. An sshfs drive can refuse to show a target that leads out of it, or show another one,
// and then the length it reports for the link still is the stored target's.
pub(super) fn holds(at: &Path, meta: &Metadata, target: &OsStr) -> bool {
    if !meta.is_symlink() {
        return false;
    }
    let (to, sized) = (Path::new(target), meta.len() == target.len() as u64);
    match std::fs::read_link(at) {
        Ok(shown) => shown.as_os_str() == target || sized && rewritten(at, &shown, to).unwrap_or(false),
        Err(e) => {
            let leaves = to.is_absolute() || to.components().any(|part| part == Component::ParentDir);
            e.kind() == ErrorKind::PermissionDenied && sized && leaves
        }
    }
}

// sshfs with transform_symlinks shows an absolute target as the way from the link to the same place on the drive.
fn rewritten(at: &Path, shown: &Path, target: &Path) -> Option<bool> {
    if !target.is_absolute() || shown.is_absolute() {
        return None;
    }
    let mounts = iomount::mount_table().ok()?;
    // The folder is reached through its descriptor, and the drive counts the way from its real name.
    let folder = at.parent()?.canonicalize().ok()?;
    let mount = mounts.enclosing_spelled(&folder)?;
    if !mount.fstype().eq_ignore_ascii_case("fuse.sshfs") {
        return None;
    }
    let link = folder.strip_prefix(mount.mount()).ok()?.join(at.file_name()?);
    let way = |base: &Path| target.strip_prefix(base).is_ok_and(|rest| same_parts(&way_to(&link, rest), shown));
    let source = unescape_path(mount.source());
    Some(match served(&source) {
        Some(base) => way(base),
        // The mount names a folder below the login folder, or no folder, so any part of the target can be the served one.
        None => target.ancestors().any(way),
    })
}

// Sample input: "me@nas:/srv/files" serves /srv/files, and "me@nas:files" does not say where that is.
fn served(source: &Path) -> Option<&Path> {
    let source = source.as_os_str().as_bytes();
    let colon = source.windows(2).position(|pair| pair == b":/")?;
    Some(Path::new(OsStr::from_bytes(&source[colon + 1..])))
}

// Both paths start at the root of the drive. The link's own name is not a step on the way.
fn way_to(link: &Path, target: &Path) -> PathBuf {
    let shared = link.components().zip(target.components()).take_while(|(a, b)| a == b).count();
    let up = link.components().count().saturating_sub(shared + 1);
    std::iter::repeat_n(Component::ParentDir, up).chain(target.components().skip(shared)).collect()
}

// sshfs writes "." for the link's own folder.
fn same_parts(a: &Path, b: &Path) -> bool {
    let parts = |path: &'_ Path| path.components().filter(|part| *part != Component::CurDir).map(|part| part.as_os_str().to_owned()).collect::<Vec<_>>();
    parts(a) == parts(b)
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
