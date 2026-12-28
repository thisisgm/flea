//! Mount paths and device identities from the Linux kernel's mountinfo table.
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Read the kernel mount table without losing rows to a non-UTF-8 name.
pub fn read() -> io::Result<String> {
    read_path("/proc/self/mountinfo")
}

pub fn read_path(path: impl AsRef<Path>) -> io::Result<String> {
    std::fs::read(path).map(decode)
}

pub fn read_from(mut source: impl Read) -> io::Result<String> {
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes)?;
    Ok(decode(bytes))
}

/// Keep valid text as-is and spell invalid bytes using the kernel's octal escape syntax.
pub fn decode(bytes: Vec<u8>) -> String {
    let bytes = match String::from_utf8(bytes) {
        Ok(text) => return text,
        Err(error) => error.into_bytes(),
    };
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for &byte in chunk.invalid() {
            text.push('\\');
            for shift in [6, 3, 0] {
                text.push(char::from(b'0' + ((byte >> shift) & 7)));
            }
        }
    }
    text
}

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
        let root = crate::mount_fields::unescape_path(fields.next()?).into_owned();
        let point = crate::mount_fields::unescape_path(fields.next()?).into_owned();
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
        assert_eq!(
            crate::mount_fields::unescape_path("literal\\400").as_ref(),
            Path::new("literal\\400")
        );
    }

    #[test]
    fn mountinfo_keeps_other_mounts_and_distinguishes_raw_names() {
        let bytes = b"1 0 8:1 / / rw - ext4 /dev/root rw\n\
                      2 1 0:40 / /mnt/caf\xe9\\040disk rw - fuse.sshfs nas:/ rw\n\
                      3 1 0:41 / /mnt/caf\xef\xbf\xbd\\040disk rw - tmpfs tmpfs rw\n";
        let fixture = crate::backend::testdir::TestDir::new("mountinfo-bytes");
        let file = fixture.join("mountinfo");
        std::fs::write(&file, bytes).unwrap();
        let body = read_path(&file).unwrap();
        assert_eq!(read_from(std::fs::File::open(file).unwrap()).unwrap(), body);
        assert_eq!(
            read_path(fixture.join("missing")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let mounts: Vec<_> = entries(&body).collect();
        assert_eq!(mounts.len(), 3);
        assert_eq!(mounts[0].point, Path::new("/"));
        assert_eq!(
            mounts[1].point.as_os_str().as_encoded_bytes(),
            b"/mnt/caf\xe9 disk"
        );
        assert_eq!(mounts[1].kind, "fuse.sshfs");
        assert_eq!(mounts[2].point, Path::new("/mnt/caf\u{fffd} disk"));
        assert_eq!(mounts[2].kind, "tmpfs");
        let rows = crate::ui_logic_network_shares::rail::rebuild("", &[], &body, "");
        assert_eq!(rows.len(), 1);
        assert_eq!(crate::bytename::exact(&rows[0].path), mounts[1].point);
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

#[cfg(unix)]
#[path = "mount_table_watch.rs"]
mod watch;
#[cfg(not(unix))]
#[path = "platform/windows/mount_table_watch.rs"]
mod watch;
pub use watch::{inotify_reliable, MountWatch};

#[path = "mount_table_resolve.rs"]
mod resolve;
pub use resolve::{
    is_autofs, path_lexically_under, path_under_volume, path_under_volume_in,
    resolve_existing_to_mount, resolve_to_mount, resolve_under_mount, Ahead, VolumeLookup,
};
