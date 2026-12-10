//! Resolve preview paths one component at a time, checking storage policy before each lookup.

use flea::ui_logic_preview_core::storage;
use std::{
    cell::OnceCell,
    ffi::OsString,
    fs::{self, Metadata},
    io,
    os::unix::ffi::OsStringExt,
    path::{Component, Path, PathBuf},
};

/// The storage classes the preview's load rules name, as the backend's extclass words them.
pub(super) const CLASSES: [&str; 4] = ["", "network", "phone", "usb"];

#[derive(Clone, Copy)]
enum Class {
    Local,
    Network,
    Phone,
    Usb,
}

struct Mount<'a> {
    point: PathBuf,
    kind: &'a str,
    device: &'a str,
    class: OnceCell<Class>,
}

/// The mount table's octal escapes (space, tab, newline, backslash) decoded.
fn unescape(field: &str) -> OsString {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let octal = bytes.get(at + 1..at + 4).filter(|digits| {
            bytes[at] == b'\\'
                && (b'0'..=b'3').contains(&digits[0])
                && digits[1..]
                    .iter()
                    .all(|digit| (b'0'..=b'7').contains(digit))
        });
        match octal {
            Some(digits) => {
                out.push(
                    digits
                        .iter()
                        .fold(0u8, |value, digit| value * 8 + (digit - b'0')),
                );
                at += 4;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    OsString::from_vec(out)
}

impl Mount<'_> {
    fn class_at(&self, path: &Path, next: Option<&PathBuf>) -> Class {
        if self.kind == "fuse.gvfsd-fuse" {
            // The gvfs mount itself takes the rule of the share we are about to enter.
            let share = path
                .strip_prefix(&self.point)
                .ok()
                .and_then(|tail| tail.iter().next())
                .or_else(|| next.map(|part| part.as_os_str()));
            if share.is_some_and(|share| storage::phone_share(share.as_encoded_bytes())) {
                return Class::Phone;
            }
        }
        *self
            .class
            .get_or_init(|| class_of(self.kind, || storage::usb(self.device)))
    }
}

fn class_of(kind: &str, usb: impl FnOnce() -> bool) -> Class {
    if storage::network(kind) {
        Class::Network
    } else if usb() {
        Class::Usb
    } else {
        Class::Local
    }
}

pub(super) struct Mounts<'a>(Vec<Mount<'a>>);

impl<'a> Mounts<'a> {
    pub(super) fn parse(table: &'a str) -> Self {
        Self(
            table
                .lines()
                .filter_map(|line| {
                    let (head, tail) = line.split_once(" - ")?;
                    let mut fields = head.split_whitespace();
                    Some(Mount {
                        device: fields.nth(2)?,
                        point: PathBuf::from(unescape(fields.nth(1)?)),
                        kind: tail.split_whitespace().next()?,
                        class: OnceCell::new(),
                    })
                })
                .collect(),
        )
    }

    fn allows(&self, path: &Path, next: Option<&PathBuf>, loads: [bool; 4]) -> bool {
        self.0
            .iter()
            .filter(|mount| path.starts_with(&mount.point))
            .max_by_key(|mount| mount.point.components().count())
            .is_some_and(|mount| loads[mount.class_at(path, next) as usize])
    }

    /// The resolved path and final metadata, or None when a component's storage holds it.
    /// No following stat is needed after the checked walk.
    pub(super) fn resolve(
        &self,
        path: &Path,
        loads: [bool; 4],
    ) -> io::Result<Option<(PathBuf, Metadata)>> {
        fn parts(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
            path.components()
                .rev()
                .map(|component| PathBuf::from(component.as_os_str()))
        }
        let mut pending: Vec<_> = parts(path).collect();
        let mut resolved = PathBuf::from("/");
        let mut metadata = None;
        let mut hops = 0;
        while let Some(part) = pending.pop() {
            match part.components().next() {
                Some(Component::RootDir) => resolved = PathBuf::from("/"),
                Some(Component::ParentDir) => {
                    resolved.pop();
                }
                Some(Component::Normal(name)) => {
                    let candidate = resolved.join(name);
                    if !self.allows(&candidate, pending.last(), loads) {
                        return Ok(None);
                    }
                    let meta = fs::symlink_metadata(&candidate)?;
                    if meta.is_symlink() {
                        hops += 1;
                        if hops > 40 {
                            return Err(io::Error::other("Too many symbolic links"));
                        }
                        pending.extend(parts(&fs::read_link(candidate)?));
                        continue;
                    }
                    if !pending.is_empty() && !meta.is_dir() {
                        return Err(io::ErrorKind::NotADirectory.into());
                    }
                    resolved = candidate;
                    metadata = Some(meta);
                    continue;
                }
                _ => continue,
            }
            metadata = None;
        }
        if let Some(metadata) = metadata {
            return Ok(Some((resolved, metadata)));
        }
        if !self.allows(&resolved, None, loads) {
            return Ok(None);
        }
        let metadata = fs::symlink_metadata(&resolved)?;
        Ok(Some((resolved, metadata)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_child_targets_are_rejected_before_the_first_lookup_on_their_mount() {
        let dir = std::env::temp_dir().join(format!("flea-list-mount-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("plain")).unwrap();
        let link = |name, to: &Path| std::os::unix::fs::symlink(to, dir.join(name)).unwrap();
        link("local", Path::new("plain"));
        link("nas", Path::new("share/docs"));
        link("chain", Path::new("nas"));
        link("phone", &dir.join("gvfs/mtp:host=Pixel/DCIM"));
        link("iphone", &dir.join("gvfs/afc:host=00008030/DCIM"));
        // These mount paths do not exist. Returning Held instead of ENOENT proves the mount is checked first.
        let table = format!(
            "21 1 0:20 / / rw - btrfs src rw
57 1 0:50 / {0}/share rw - fuse.rclone src rw
58 1 0:51 / {0}/gvfs rw - fuse.gvfsd-fuse src rw
",
            dir.display(),
        );
        let mounts = Mounts::parse(&table);
        let local = [true, false, false, true];
        assert!(mounts
            .resolve(&dir.join("local"), local)
            .unwrap()
            .unwrap()
            .1
            .is_dir());
        for name in ["nas", "chain", "phone", "iphone"] {
            assert!(mounts.resolve(&dir.join(name), local).unwrap().is_none());
        }
        let phone = [true, false, true, true];
        let network = [true, true, false, true];
        // A phone share follows the phone rule, never the network one; past the rule the missing path answers.
        for name in ["phone", "iphone"] {
            assert_eq!(
                mounts.resolve(&dir.join(name), phone).unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
            assert!(mounts.resolve(&dir.join(name), network).unwrap().is_none());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_fuse_uses_block_device_detection() {
        assert!(matches!(class_of("fuse.portal", || false), Class::Local));
        assert!(matches!(class_of("fuseblk", || true), Class::Usb));
        assert!(matches!(class_of("fuse.sshfs", || true), Class::Network));
    }
}
