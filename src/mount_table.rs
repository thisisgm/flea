//! Mount paths and device identities from the Linux kernel's mountinfo table.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

pub struct Mount<'a> {
    pub id: &'a str,
    pub point: PathBuf,
    pub root: PathBuf,
    pub device: &'a str,
    pub kind: &'a str,
    pub source: &'a str,
}

// Sample input: `23 1 8:13 /@data /mnt/My\040Disk rw shared:7 - ext4 /dev/sda13 rw` yields id "23", point "/mnt/My Disk", root "/@data", device "8:13", kind "ext4", source "/dev/sda13".
pub fn entries(body: &str) -> impl Iterator<Item = Mount<'_>> {
    body.lines().filter_map(|line| {
        let (mount, fs) = line.split_once(" - ")?;
        let mut fields = mount.split_ascii_whitespace();
        let id = fields.next()?;
        let _parent = fields.next()?;
        let device = fields.next()?;
        let root = path(fields.next()?);
        let point = path(fields.next()?);
        fields.next()?;
        let mut fs = fs.split_ascii_whitespace();
        let kind = fs.next()?;
        let source = fs.next()?;
        Some(Mount {
            id,
            point,
            root,
            device,
            kind,
            source,
        })
    })
}

// Sample input: "/mnt/My\\040Disk" decodes to "/mnt/My Disk"; out-of-range "literal\\400" stays unchanged.
fn path(field: &str) -> PathBuf {
    let mut bytes = field.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    while let Some((&byte, tail)) = bytes.split_first() {
        if byte == b'\\'
            && let Some((octal, rest)) = tail.split_first_chunk::<3>()
                && octal.iter().all(|byte| (b'0'..=b'7').contains(byte)) {
                    let value = octal
                        .iter()
                        .fold(0u16, |n, &byte| n * 8 + u16::from(byte - b'0'));
                    if let Ok(value) = u8::try_from(value) {
                        decoded.push(value);
                        bytes = rest;
                        continue;
                    }
                }
        decoded.push(byte);
        bytes = tail;
    }
    PathBuf::from(OsString::from_vec(decoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mountinfo_reads_device_and_kernel_escaped_paths() {
        let body = "junk\n23 1 8:13 /@data /mnt/My\\040Disk rw shared:7 - ext4 /dev/sda13 rw\n";
        let entries: Vec<_> = entries(body).collect();
        let [mount] = &entries[..] else {
            panic!("one kernel mount")
        };
        assert_eq!(mount.point, PathBuf::from("/mnt/My Disk"));
        assert_eq!(mount.root, PathBuf::from("/@data"));
        assert_eq!(
            (mount.id, mount.device, mount.kind, mount.source),
            ("23", "8:13", "ext4", "/dev/sda13")
        );
        assert_eq!(path("literal\\400"), PathBuf::from("literal\\400"));
    }

    #[test]
    fn nearest_mount_walk_resolves_relative_links_and_parent_components() {
        use std::{io::ErrorKind, path::Path};
        let resolved = resolve_for_mount(
            Path::new("/base/dir/link/keys.toml"),
            true,
            |_| false,
            |path| match path.to_str() {
                Some("/base/dir/link") => Ok("../target".into()),
                Some("/base/target/keys.toml") => Err(ErrorKind::NotFound.into()),
                _ => Err(ErrorKind::InvalidInput.into()),
            },
        );
        assert_eq!(resolved, Some("/base/target".into()));
    }

    #[test]
    fn nearest_mount_walk_stops_at_a_non_directory() {
        use std::{io::ErrorKind, path::Path};
        let resolved = resolve_for_mount(
            Path::new("/base/file/keys.toml"),
            true,
            |_| false,
            |path| {
                let kind = if path.ends_with("keys.toml") {
                    ErrorKind::NotADirectory
                } else {
                    ErrorKind::InvalidInput
                };
                Err(kind.into())
            },
        );
        assert_eq!(resolved, Some("/base/file".into()));
    }

    #[test]
    fn mount_walk_rejects_more_than_the_kernel_link_limit() {
        use std::{cell::Cell, path::Path};
        let reads = Cell::new(0);
        let resolved = resolve_for_mount(
            Path::new("/loop"),
            true,
            |_| false,
            |_| {
                reads.set(reads.get() + 1);
                Ok("loop".into())
            },
        );
        // Linux MAXSYMLINKS: 40 hops succeed, the 41st must fail.
        const LINUX_MAXSYMLINKS: usize = 40;
        assert_eq!(resolved, None);
        assert_eq!(reads.get(), LINUX_MAXSYMLINKS + 1);
    }
}

// Linux MAXSYMLINKS bounds the number of links followed in one lookup.
const MAX_LINK_HOPS: usize = 40;

/// Resolve links until a caller-supplied mount boundary, optionally accepting the nearest existing ancestor.
pub fn resolve_for_mount(
    path: &std::path::Path,
    nearest: bool,
    stop: impl Fn(&std::path::Path) -> bool,
    mut read_link: impl FnMut(&std::path::Path) -> std::io::Result<PathBuf>,
) -> Option<PathBuf> {
    use std::{io::ErrorKind, path::Component};
    let parts = |path: &std::path::Path| -> Vec<OsString> {
        path.components()
            .filter(|c| matches!(c, Component::Normal(_) | Component::ParentDir))
            .rev()
            .map(|c| c.as_os_str().to_owned())
            .collect()
    };
    let mut todo = parts(path);
    let mut at = PathBuf::from("/");
    let mut hops = 0;
    while let Some(name) = todo.pop() {
        if name == ".." {
            at.pop();
            continue;
        }
        let next = at.join(&name);
        if stop(&next) {
            let mut out = next;
            out.extend(todo.iter().rev());
            return Some(out);
        }
        match read_link(&next) {
            Ok(target) => {
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    return None;
                }
                if target.is_absolute() {
                    at = PathBuf::from("/");
                }
                todo.extend(parts(&target));
            }
            Err(e) if e.kind() == ErrorKind::InvalidInput => at = next,
            Err(e)
                if nearest
                    && matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Some(at);
            }
            Err(_) => return None,
        }
    }
    Some(at)
}

#[path = "mount_table_watch.rs"]
mod watch;
pub use watch::{inotify_reliable, MountWatch};

#[path = "mount_table_resolve.rs"]
mod resolve;
pub use resolve::{
    is_autofs, path_lexically_under, path_under_volume, path_under_volume_in,
    resolve_existing_to_mount, resolve_to_mount, resolve_under_mount, Ahead, VolumeLookup,
};
