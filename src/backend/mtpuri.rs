use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Components, Path, PathBuf};
use std::sync::OnceLock;

struct Roots {
    standard: PathBuf,
    session: Option<PathBuf>,
}

impl Roots {
    fn current() -> &'static Self {
        static ROOTS: OnceLock<Roots> = OnceLock::new();
        ROOTS.get_or_init(|| Roots {
            standard: PathBuf::from(format!(
                "/run/user/{}/gvfs",
                crate::backend::manifestdir::current_uid()
            )),
            session: flea::userfile::env_dir("XDG_RUNTIME_DIR").map(|root| root.join("gvfs")),
        })
    }

    // Sample input: /run/user/1000/gvfs/mtp:host=Phone/Storage/a gives Phone and Storage/a.
    fn split<'a>(&self, path: &'a Path) -> Option<(&'a [u8], Components<'a>)> {
        let relative = path.strip_prefix(&self.standard).ok().or_else(|| {
            self.session
                .as_ref()
                .and_then(|root| path.strip_prefix(root).ok())
        })?;
        let mut parts = relative.components();
        let Component::Normal(mount) = parts.next()? else {
            return None;
        };
        let host = mount.as_bytes().strip_prefix(b"mtp:host=")?;
        if host.is_empty() || host.contains(&b',') || host.contains(&b'=') {
            return None;
        }
        Some((host, parts))
    }
}

// Reading an MTP object through FUSE during a push can block the same daemon that must serve the read.
pub(in crate::backend::copyfile) fn uses_gio(src: &Path, dst: &Path) -> bool {
    let roots = Roots::current();
    roots.split(dst).is_some() && roots.split(src).is_none()
}

// Sample input: Phone%25 and 5: Storage/-a#.jpg give mtp://Phone%25/5%3A%20Storage/-a%23.jpg.
fn uri_in(roots: &Roots, path: &Path) -> Option<String> {
    let (mut host, parts) = roots.split(path)?;
    let mut uri = String::from("mtp://");
    // GVFS already escapes host values in its mount spec, including the legacy USB address.
    while let Some((&byte, rest)) = host.split_first() {
        if byte == b'%'
            && rest
                .get(..2)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        {
            uri.push('%');
            uri.push(char::from(rest[0]));
            uri.push(char::from(rest[1]));
            host = &rest[2..];
        } else {
            escape_byte(&mut uri, byte);
            host = rest;
        }
    }
    uri.push('/');
    for (index, part) in parts.enumerate() {
        let Component::Normal(part) = part else {
            return None;
        };
        if index > 0 {
            uri.push('/');
        }
        for &byte in part.as_bytes() {
            escape_byte(&mut uri, byte);
        }
    }
    Some(uri)
}

fn escape_byte(uri: &mut String, byte: u8) {
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
        uri.push(char::from(byte));
    } else {
        let _ = write!(uri, "%{byte:02X}");
    }
}

pub(super) fn target_uri(path: &Path) -> Option<String> {
    uri_in(Roots::current(), path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn uri(path: &Path) -> Option<String> {
        uri_in(
            &Roots {
                standard: "/run/user/1000/gvfs".into(),
                session: Some("/session/runtime/gvfs".into()),
            },
            path,
        )
    }

    #[test]
    fn uses_gio_only_when_the_source_is_outside_mtp() {
        let root = &Roots::current().standard;
        let source = root.join("mtp:host=First/Storage/file");
        let target = root.join("mtp:host=Second/Storage/file");
        let local = Path::new("/tmp/local-file");
        assert!(uses_gio(local, &target));
        assert!(!uses_gio(&source, &target));
        assert!(!uses_gio(&source, local));
    }

    #[test]
    fn encodes_path_bytes_and_preserves_the_escaped_gvfs_host() {
        let name = OsStr::from_bytes(b"-a #?%\xc3\xa9\xff");
        let path =
            Path::new("/run/user/1000/gvfs/mtp:host=Phone%25%23/5: SD Card install").join(name);
        assert_eq!(
            uri(&path).as_deref(),
            Some("mtp://Phone%25%23/5%3A%20SD%20Card%20install/-a%20%23%3F%25%C3%A9%FF")
        );
        assert_eq!(
            uri(Path::new(
                "/session/runtime/gvfs/mtp:host=%5Busb%3A002%2C009%5D/s/file"
            ))
            .as_deref(),
            Some("mtp://%5Busb%3A002%2C009%5D/s/file")
        );
    }

    #[test]
    fn only_the_session_and_standard_mtp_mounts_are_targets() {
        for path in [
            "/home/gm/gvfs/mtp:host=Phone/path",
            "/run/user/1001/gvfs/mtp:host=Phone/path",
            "/run/user/1000/gvfs/smb-share:server=Phone/path",
            "/run/user/1000/gvfs/mtp:host=/path",
            "/run/user/1000/gvfs/mtp:host=Phone/../other/path",
        ] {
            assert_eq!(uri(Path::new(path)), None, "{path}");
        }
    }
}
