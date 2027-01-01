//! Recognizes startup URIs (`trash://`, local `file://`, and unsupported URI schemes)
//! shared across the CLI, TUI, and GUI frontends.
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// Canonical representation passed between `flea` and `flea-gui`.
pub const CANONICAL: &str = "trash:///";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrashUri {
    /// `trash://`, `trash:///`, `TRASH:///`, or root with extra slashes / query / fragment.
    Root,
    /// A `trash://...` URI naming an item or host (for example `trash:///foo`).
    Subpath,
}

/// Returns the RFC 3986 scheme when `raw` starts with `<scheme>://`
/// (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`).
pub fn authority_scheme(raw: &str) -> Option<&str> {
    let (scheme, _) = raw.split_once("://")?;
    let mut bytes = scheme.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        Some(scheme)
    } else {
        None
    }
}

/// Classifies a `trash://` URI case-insensitively; returns `None` for any other scheme or path.
pub fn parse(raw: &str) -> Option<TrashUri> {
    let scheme = raw.get(..8)?;
    if !scheme.eq_ignore_ascii_case("trash://") {
        return None;
    }
    let rest = &raw[8..];
    let without_suffix = rest.split(['?', '#']).next().unwrap_or(rest);
    if without_suffix.bytes().all(|b| b == b'/') {
        Some(TrashUri::Root)
    } else {
        Some(TrashUri::Subpath)
    }
}

/// True when `raw` names the Trash root (`trash://`, `trash:///`, `TRASH:///`, etc.).
pub fn is_root(raw: &str) -> bool {
    parse(raw) == Some(TrashUri::Root)
}

/// Returns the path portion of a local `file:///` or `file://localhost/` URI;
/// nonlocal authorities (such as `file://remote/tmp/a`) and bare `file://` return `None`.
pub fn local_file_uri_rest(raw: &str) -> Option<&str> {
    let scheme = raw.get(..7)?;
    if !scheme.eq_ignore_ascii_case("file://") {
        return None;
    }
    let body = &raw[7..];
    let (authority, rest) = match body.find('/') {
        Some(cut) => (&body[..cut], &body[cut..]),
        None => (body, ""),
    };
    if authority.is_empty() {
        return rest.starts_with('/').then_some(rest);
    }
    if authority.eq_ignore_ascii_case("localhost") {
        return Some(if rest.is_empty() { "/" } else { rest });
    }
    None
}

/// Decodes `%XX` triplets into raw bytes, preserving malformed triplets literally.
pub fn percent_decode_bytes(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2]))
        {
            out.push(hi << 4 | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes a URI path portion once, preserving non-UTF-8 bytes via `bytename::exact`.
pub fn uri_path(rest: &str) -> PathBuf {
    match String::from_utf8(percent_decode_bytes(rest)) {
        Ok(text) => crate::bytename::exact(text),
        Err(raw) => PathBuf::from(std::ffi::OsString::from_vec(raw.into_bytes())),
    }
}

/// Decodes a local `file:///` or `file://localhost/` URI into a local filesystem path.
pub fn local_file_uri(raw: &str) -> Option<PathBuf> {
    local_file_uri_rest(raw).map(uri_path)
}

/// Validates a startup positional argument at the URI boundary.
/// Plain local paths (including names with `:` that are not `<scheme>://`) pass through.
pub fn validate_startup_uri(raw: &str) -> Result<(), String> {
    let Some(scheme) = authority_scheme(raw) else {
        return Ok(());
    };
    if scheme.eq_ignore_ascii_case("trash") {
        if parse(raw) == Some(TrashUri::Root) {
            return Ok(());
        }
        return Err("trash:// URIs only open the Trash root (use trash:///)".to_string());
    }
    if scheme.eq_ignore_ascii_case("file") {
        if local_file_uri_rest(raw).is_some() {
            return Ok(());
        }
        return Err(
            "nonlocal file:// URIs are not supported (use file:/// or file://localhost/)"
                .to_string(),
        );
    }
    Err(format!(
        "unsupported URI scheme \"{scheme}://\" (only local paths, file:///, and trash:/// are supported)"
    ))
}

/// Validates a `--select` argument at the URI boundary.
pub fn validate_select_uri(raw: &str) -> Result<(), String> {
    let Some(scheme) = authority_scheme(raw) else {
        return Ok(());
    };
    if scheme.eq_ignore_ascii_case("trash") {
        return Err("--select cannot reveal a trash:// URI".to_string());
    }
    if scheme.eq_ignore_ascii_case("file") {
        if local_file_uri_rest(raw).is_some() {
            return Ok(());
        }
        return Err(
            "nonlocal file:// URIs are not supported for --select (use file:/// or file://localhost/)"
                .to_string(),
        );
    }
    Err(format!(
        "unsupported URI scheme \"{scheme}://\" for --select (only local paths and file:/// are supported)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_forms_are_recognized_case_insensitively() {
        for raw in [
            "trash://",
            "trash:///",
            "trash:////",
            "TRASH://",
            "TRASH:///",
            "Trash:///",
            "trash:///?sort=date",
            "trash:///#top",
            "trash://?x=1",
        ] {
            assert_eq!(parse(raw), Some(TrashUri::Root), "{raw:?}");
            assert!(is_root(raw), "{raw:?}");
            assert_eq!(validate_startup_uri(raw), Ok(()), "{raw:?}");
            assert!(validate_select_uri(raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn subpaths_and_hosts_are_distinguished_from_root() {
        for raw in [
            "trash:///foo",
            "trash:///dir/file.txt",
            "TRASH:///item.txt",
            "trash://host/foo",
            "trash:///.",
            "trash:///..",
        ] {
            assert_eq!(parse(raw), Some(TrashUri::Subpath), "{raw:?}");
            assert!(!is_root(raw), "{raw:?}");
            assert!(validate_startup_uri(raw).is_err(), "{raw:?}");
            assert!(validate_select_uri(raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn non_trash_paths_and_schemes_return_none() {
        for raw in [
            "",
            "trash:",
            "trash:/",
            "./trash:///",
            "/tmp/trash:///",
            "file:///tmp",
            "smb://host/share",
            "trashed:///",
        ] {
            assert_eq!(parse(raw), None, "{raw:?}");
            assert!(!is_root(raw), "{raw:?}");
        }
    }

    #[test]
    fn authority_scheme_and_uri_boundary_distinguish_uris_from_local_paths() {
        for local in [
            "",
            "trash:",
            "foo:bar",
            "foo:bar/baz",
            "/tmp/smb://host/share",
            "./smb://host/share",
            "123://not-a-scheme",
            "://empty",
            "a/b://c",
            "file:///tmp/My%20Dir",
            "FILE://localhost/tmp/a",
        ] {
            assert_eq!(validate_startup_uri(local), Ok(()), "{local:?}");
            assert_eq!(validate_select_uri(local), Ok(()), "{local:?}");
        }
        for bad in [
            "file://",
            "file://remote/tmp/a",
            "FILE://otherhost/tmp",
            "smb://host/share",
            "sftp://user@host/path",
            "http://example.com/dir",
            "custom+v1.0-x://host/path",
        ] {
            assert!(validate_startup_uri(bad).is_err(), "startup {bad:?}");
            assert!(validate_select_uri(bad).is_err(), "select {bad:?}");
        }
    }
}
