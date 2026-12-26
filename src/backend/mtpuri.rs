use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Components, Path, PathBuf};
use std::sync::OnceLock;

fn standard_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        PathBuf::from(format!(
            "/run/user/{}/gvfs",
            crate::backend::manifestdir::current_uid()
        ))
    })
}

// Sample input: "/session/runtime/gvfs/mtp:host=Phone/Storage" gives "mtp:host=Phone/Storage".
fn relative(path: &Path) -> Option<PathBuf> {
    use flea::bytename::ExactText as _;

    let path = &*crate::backend::opsreq::destdir::spelled(path);
    if let Ok(relative) = path.strip_prefix(standard_root()) {
        return Some(relative.to_owned());
    }
    let text = path.exact_text();
    let (root, relative) = crate::backend::gvfsroot::gvfs_split(&text)?;
    // The GIO push runs in this session, so a different user's bridge cannot be its target.
    if flea::gvfs_paths::split_standard(&text, "/run/user/").is_some()
        && flea::userfile::env_dir("XDG_RUNTIME_DIR")
            .is_none_or(|session| session.join("gvfs") != Path::new(root))
    {
        return None;
    }
    Some(flea::bytename::exact(relative))
}

// Sample input: "mtp:host=Phone/Storage/a" gives host Phone and path Storage/a.
fn split(relative: &Path) -> Option<(&[u8], Components<'_>)> {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::backend::copyfile) enum GvfsRoute {
    Upload,
    Download,
}

// Supported GVFS network mounts for native gio copy: sftp and smb-share (WebDAV stays on FUSE).
fn gvfs_network_path(path: &Path, allow_sftp: bool) -> bool {
    let Some(rel) = relative(path) else {
        return false;
    };
    let mut parts = rel.components();
    let Some(Component::Normal(mount)) = parts.next() else {
        return false;
    };
    let bytes = mount.as_bytes();
    let Some(colon) = bytes.iter().position(|&b| b == b':') else {
        return false;
    };
    let scheme = &bytes[..colon];
    let supported = (allow_sftp && scheme.eq_ignore_ascii_case(b"sftp"))
        || scheme.eq_ignore_ascii_case(b"smb-share");
    if !supported || colon + 1 >= bytes.len() {
        return false;
    }
    let mut has_child = false;
    for part in parts {
        if !matches!(part, Component::Normal(_)) {
            return false;
        }
        has_child = true;
    }
    has_child
}

// Native gio runs only when one side is a supported GVFS network share and the other is outside GVFS.
pub(in crate::backend::copyfile) fn gvfs_route(src: &Path, dst: &Path) -> Option<GvfsRoute> {
    gvfs_copy_route(src, dst, true)
}

pub(in crate::backend::copyfile) fn gvfs_copy_route(
    src: &Path,
    dst: &Path,
    allow_sftp_download: bool,
) -> Option<GvfsRoute> {
    let any_gvfs = |path: &Path| crate::backend::gvfsroot::gvfs_class(path).is_some();
    if gvfs_network_path(dst, true) && !any_gvfs(src) {
        Some(GvfsRoute::Upload)
    } else if gvfs_network_path(src, allow_sftp_download) && !any_gvfs(dst) {
        Some(GvfsRoute::Download)
    } else {
        None
    }
}

// Reading an MTP object through FUSE during a push can block the same daemon that serves the read.
pub(in crate::backend::copyfile) fn uses_gio(src: &Path, dst: &Path) -> bool {
    fn is_mtp(path: &Path) -> bool {
        relative(path).is_some_and(|relative| split(&relative).is_some())
    }
    is_mtp(dst) && !is_mtp(src)
}

// Sample input: "mtp:host=P%25/5: S/-a#.jpg" -> "mtp://P%25/5%3A%20S/-a%23.jpg".
pub(super) fn target_uri(path: &Path) -> Option<String> {
    let relative = relative(path)?;
    let (mut host, parts) = split(&relative)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn uses_gio_only_when_the_source_is_outside_mtp() {
        let root = standard_root();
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
        let path = standard_root()
            .join("mtp:host=Phone%25%23/5: SD Card install")
            .join(name);
        assert_eq!(
            target_uri(&path).as_deref(),
            Some("mtp://Phone%25%23/5%3A%20SD%20Card%20install/-a%20%23%3F%25%C3%A9%FF")
        );
        crate::backend::gvfsroot::with_test_bridge("/home/u/My Bridge", || {
            let path = Path::new("/home/u/My Bridge/mtp:host=%5Busb%3A002%2C009%5D/s/file");
            assert_eq!(
                target_uri(path).as_deref(),
                Some("mtp://%5Busb%3A002%2C009%5D/s/file"),
            );
            assert!(uses_gio(Path::new("/tmp/local-file"), path));
            assert!(!uses_gio(path, path));
        });
    }

    #[test]
    fn ordinary_lookalikes_and_invalid_mtp_paths_are_not_targets() {
        assert_eq!(target_uri(Path::new("/home/u/gvfs/mtp:host=Phone/path")), None);
        for path in [
            "smb-share:server=Phone/path",
            "mtp:host=/path",
            "mtp:host=Phone/../other/path",
        ] {
            assert_eq!(target_uri(&standard_root().join(path)), None, "{path}");
        }
    }

    #[test]
    fn only_the_current_users_standard_and_session_mtp_roots_are_targets() {
        const CHILD: &str = "FLEA_TEST_MTP_SESSION_ROOTS";
        const SESSION: &str = "/session/runtime";
        if std::env::var_os(CHILD).is_none() {
            let module = module_path!().split_once("::").unwrap().1;
            let test = format!(
                "{module}::only_the_current_users_standard_and_session_mtp_roots_are_targets",
            );
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &test])
                .env(CHILD, "1")
                .env("XDG_RUNTIME_DIR", SESSION)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}");
            return;
        }

        let user = crate::backend::manifestdir::current_uid();
        let other = if user == 1001 { 1002 } else { 1001 };
        let foreign = format!("/run/user/{other}/gvfs/mtp:host=Phone/path");
        assert_eq!(target_uri(Path::new(&foreign)), None);
        let session = Path::new(SESSION).join("gvfs/mtp:host=Phone/path");
        assert_eq!(target_uri(&session).as_deref(), Some("mtp://Phone/path"));
        assert!(uses_gio(Path::new("/tmp/local-file"), &session));
    }
}
