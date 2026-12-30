//! Recognizes `trash://` startup URIs shared across the CLI, TUI, and GUI frontends.

/// Canonical representation passed between `flea` and `flea-gui`.
pub const CANONICAL: &str = "trash:///";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrashUri {
    /// `trash://`, `trash:///`, `TRASH:///`, or root with extra slashes / query / fragment.
    Root,
    /// A `trash://...` URI naming an item or host (for example `trash:///foo`).
    Subpath,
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
}
