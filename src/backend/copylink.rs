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
use std::os::unix::fs::{MetadataExt, symlink};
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
// and the length it reports for the link still is the stored target's. So there the length has to agree as well, even where the
// bytes shown are the right ones. No other drive does that.
pub(super) fn holds(at: &Path, meta: &Metadata, target: &OsStr) -> Seen {
    if !meta.is_symlink() {
        return Seen::Replaced;
    }
    let shown = std::fs::read_link(at);
    let same = shown.as_ref().is_ok_and(|shown| shown.as_os_str() == target);
    let (link, source) = match drive(at, meta.dev()) {
        LinkDrive::Sshfs(link, source) => (link, source),
        LinkDrive::Other => return if same { Seen::Ours } else { Seen::Replaced },
        LinkDrive::Unknown => return Seen::Hidden,
    };
    if meta.len() != target.len() as u64 {
        return Seen::Replaced;
    }
    let to = Path::new(target);
    match shown {
        Ok(_) if same => unchanged(&link, &source, target.as_bytes()),
        Ok(shown) => rewritten(&link, &source, target.as_bytes(), shown.as_os_str().as_bytes()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied
            && (to.is_absolute() || to.components().any(|part| part == Component::ParentDir)) => Seen::Hidden,
        Err(_) => Seen::Replaced,
    }
}

enum LinkDrive {
    Sshfs(PathBuf, PathBuf),
    Other,
    Unknown,
}

fn drive(at: &Path, dev: u64) -> LinkDrive {
    let Ok(mounts) = iomount::mount_table() else { return LinkDrive::Unknown };
    let device = mounts.by_dev(dev);
    if device.is_some_and(|mount| mount.fstype() != "fuse.sshfs") {
        return LinkDrive::Other;
    }
    // Subvolumes may report a device absent from mountinfo. SSHFS also needs the link's place under its mount.
    let resolved = || {
        let folder = at.parent()?.canonicalize().ok()?;
        let mount = mounts.enclosing_raw(&folder)?;
        if mount.fstype() != "fuse.sshfs" {
            return device.is_none().then_some(LinkDrive::Other);
        }
        if device.is_some_and(|device| device.majmin() != mount.majmin()) {
            return None;
        }
        let link = mount.root().strip_prefix("/").ok()?.join(folder.strip_prefix(mount.mount()).ok()?).join(at.file_name()?);
        Some(LinkDrive::Sshfs(link, unescape_path(mount.source()).to_path_buf()))
    };
    resolved().unwrap_or(LinkDrive::Unknown)
}

// A relative target is shown as it is, and transform_symlinks can show an absolute one just the same. The length tells them apart
// only while every absolute target shown like this is longer. More slashes make a shorter one as long as it takes.
fn unchanged(link: &Path, source: &Path, target: &[u8]) -> Seen {
    if target.starts_with(b"/") {
        return Seen::Ours;
    }
    // A mount that does not name its served folder may serve the whole computer, which makes the shortest targets.
    let base = tight(served(source).unwrap_or_default());
    if shortest(link, &base, target).is_some_and(|least| least <= target.len()) { Seen::Hidden } else { Seen::Ours }
}

// sshfs with transform_symlinks shows an absolute target as the way from the link to the same place on the drive. With the
// length, that way tells the target, unless the served folder is not known or the target can be spelled in two ways.
fn rewritten(link: &Path, source: &Path, target: &[u8], shown: &[u8]) -> Seen {
    if !target.starts_with(b"/") || shown.starts_with(b"/") {
        return Seen::Replaced;
    }
    if let Some(base) = served(source).filter(|base| !loose(base) && !loose(target)) {
        return match way_to(link, base, target) {
            // A relative target of this very length would be shown just as it is, and a shorter absolute one that is filled up with
            // slashes as well.
            Some(way) if way == shown => {
                let only = way.len() != target.len() && shortest(link, base, shown) == Some(target.len());
                if only { Seen::Ours } else { Seen::Hidden }
            }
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

fn tight(path: &[u8]) -> Vec<u8> {
    let mut out = path.to_vec();
    out.dedup_by(|next, last| *next == b'/' && *last == b'/');
    out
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

// How long the shortest absolute target is that sshfs shows as `shown`. The way up says how much of the link's own folder it shares.
fn shortest(link: &Path, base: &[u8], shown: &[u8]) -> Option<usize> {
    let steps: Vec<&[u8]> = link.parent()?.components().map(|step| step.as_os_str().as_bytes()).collect();
    (0..=steps.len()).find_map(|shared| {
        let rest = shown.strip_prefix(&b"../".repeat(steps.len() - shared)[..])?;
        let rest = Some(rest).filter(|rest| !rest.is_empty() && *rest != b".");
        let mut target = base.to_vec();
        for part in steps[..shared].iter().copied().chain(rest) {
            target.push(b'/');
            target.extend_from_slice(part);
        }
        (way_to(link, base, &target).as_deref() == Some(shown)).then_some(target.len().max(1))
    })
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
