//! Filesystem classification for shares under a GVFS bridge.
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};

// The directory whose children are the per-user run folders; a test points it at a sandbox, since /run/user is not writable.
#[cfg(test)]
thread_local! {
    static RUN_USER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

// Names the sandbox that stands for /run/user on this thread, or clears it with None.
#[cfg(test)]
pub(crate) fn set_test_run_user(root: Option<&Path>) {
    RUN_USER.with(|slot| {
        *slot.borrow_mut() = root.map(|r| format!("{}/", r.exact_text().trim_end_matches('/')))
    });
}

// Sample input: "/run/user/1000//gvfs/../gvfs/smb-share:x/a" answers "/run/user/1000/gvfs/smb-share:x/a"; the text of a clean path is kept as is.
fn folded<'a>(path: &Path, text: &'a str) -> std::borrow::Cow<'a, str> {
    if !text.contains("//") && !text.contains("/./") && !text.ends_with("/.") && !text.contains("/../") && !text.ends_with("/..") {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = PathBuf::new();
    for part in path.components() {
        // A ".." pops one named segment and never climbs above the root.
        match part {
            std::path::Component::ParentDir => {
                if matches!(out.components().next_back(), Some(std::path::Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    std::borrow::Cow::Owned(out.exact_text().into_owned())
}

// Sample input: "/home/u/bridge/dav:host=slot/notes" gives the bridge root and share path.
pub(super) fn gvfs_split(text: &str) -> Option<(&str, &str)> {
    #[cfg(test)]
    {
        if let Some(found) = RUN_USER.with(|slot| {
            flea::gvfs_paths::split_standard(text, slot.borrow().as_deref()?)
        }) {
            return Some(found);
        }
        if let Some(found) = TEST_BRIDGES.with(|slot| {
            flea::gvfs_paths::split_in(text, &slot.borrow())
        }) {
            return Some(found);
        }
    }
    flea::gvfs_paths::split_on_worker(text)
}

#[cfg(test)]
thread_local! {
    static TEST_BRIDGES: std::cell::RefCell<Vec<String>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

#[cfg(test)]
pub(crate) fn with_test_bridge(path: &str, check: impl FnOnce()) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_BRIDGES.with(|slot| { slot.borrow_mut().pop(); });
        }
    }
    TEST_BRIDGES.with(|slot| slot.borrow_mut().push(path.into()));
    let _reset = Reset;
    check();
}

// The kernel resolves ".." after a symlink, so a text that names a share keeps it; the lexical fold decides only a text whose segment under gvfs/ is empty, "." or "..", or that is off the mount root.
fn mounted(path: &Path) -> Option<(String, String)> {
    let path = &*crate::backend::opsreq::destdir::spelled(path);
    let text = path.exact_text();
    let initial = gvfs_split(&text);
    if let Some((root, share)) = initial {
        let mut segments = share.split('/');
        let named = !matches!(segments.next(), Some("" | "." | ".."));
        // A ".." straight after the share name leaves it: the share is the FUSE mount's own folder, never a symlink.
        let leaves = segments.find(|segment| !segment.is_empty() && *segment != ".") == Some("..");
        if named && !leaves {
            return Some((root.to_string(), share.to_string()));
        }
    }
    let normalized = folded(path, &text);
    let (root, share) = if normalized == text {
        initial
    } else {
        gvfs_split(&normalized)
    }?;
    Some((root.to_string(), share.to_string()))
}

// Sample input: "/run/user/1000/gvfs/mtp:host=X/Storage" is classified as a phone.
pub fn gvfs_class(path: &Path) -> Option<&'static str> {
    let (_, share) = mounted(path)?;
    let share = share.to_ascii_lowercase();
    if share.starts_with("mtp:") || share.starts_with("gphoto2:") || share.starts_with("afc:") {
        Some("phone")
    } else {
        Some("network")
    }
}

// Sample input: /run/user/1000/gvfs/smb-share:server=n,share=x/dir gives backend smb-share, so false; SFTP and unknown backends keep their bits.
pub(crate) fn gvfs_modes_are_real(path: &Path) -> Option<bool> {
    let (_, share) = mounted(path)?;
    let backend = share.split(':').next().unwrap_or_default().to_ascii_lowercase();
    Some(!matches!(backend.as_str(), "smb-share" | "smb-server" | "mtp" | "afc" | "gphoto2"
        | "dav" | "davs" | "http" | "https" | "google-drive" | "onedrive"))
}

// Backends whose gio types regular files strictly by filename, never a server or provider getcontenttype.
// Sample input: "/run/user/1000/gvfs/smb-share:server=n,share=x/a.txt" -> Some(true);
// "/run/user/1000/gvfs/dav:host=n/a.txt" -> Some(false); non-GVFS -> None.
pub(crate) fn gvfs_types_by_name(path: &Path) -> Option<bool> {
    let (_, share) = mounted(path)?;
    let backend = share.split(':').next().unwrap_or_default().to_ascii_lowercase();
    Some(matches!(
        backend.as_str(),
        "smb-share" | "smb-server" | "sftp" | "ftp" | "ftps" | "nfs" | "mtp"
    ))
}

// Only SMB sends the server's own file number with a folder read, so there a number names one item.
pub(crate) fn gvfs_numbers_files(path: &Path) -> bool {
    mounted(path).is_some_and(|(_, share)| share.to_ascii_lowercase().starts_with("smb-share:"))
}

// Sample input: "/run/user/1000/gvfs/smb-share:server=n,share=x/dir" answers "/run/user/1000/gvfs/smb-share:server=n,share=x".
pub fn gvfs_root(path: &Path) -> Option<PathBuf> {
    let (root, share) = mounted(path)?;
    let name = share.split('/').next().filter(|name| !name.is_empty())?;
    Some(flea::bytename::exact(root + name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternate_bridge_shares_have_the_same_type_and_root() {
        with_test_bridge("/home/u/My Bridge", || {
            let path = Path::new("/home/u/My Bridge/mtp:host=Phone/Storage");
            assert_eq!(gvfs_class(path), Some("phone"));
            assert_eq!(
                gvfs_root(path).as_deref(),
                Some(Path::new("/home/u/My Bridge/mtp:host=Phone")),
            );
            assert_eq!(gvfs_modes_are_real(path), Some(false));
        });
    }

    // Doubled slashes, dot and dot-dot segments fold away before the gvfs root is matched, so no spelling of a mount path escapes the guard.
    #[test]
    fn an_unnormalized_gvfs_path_is_still_a_gvfs_path() {
        for spelled in ["/run/user/1000//gvfs/smb-share:server=n,share=x/a", "/run/user/1000/./gvfs/smb-share:server=n,share=x/a",
            "/run/user/1000/gvfs//smb-share:server=n,share=x/a", "//run/user/1000/gvfs/smb-share:server=n,share=x/a", "/run/user/1000/gvfs/smb-share:server=n,share=x/.",
            "/run/user/1000/gvfs/../gvfs/smb-share:server=n,share=x/a", "/run/user/1000/x/../gvfs/smb-share:server=n,share=x/a",
            "/../run/user/1000/gvfs/smb-share:server=n,share=x/a", "/run/user/1000/gvfs/smb-share:server=n,share=x/a/b/.."] {
            assert_eq!(gvfs_class(Path::new(spelled)), Some("network"), "{spelled} is a gvfs path");
            assert_eq!(gvfs_root(Path::new(spelled)).as_deref(), Some(Path::new("/run/user/1000/gvfs/smb-share:server=n,share=x")), "{spelled} roots at its share");
        }
        assert_eq!(gvfs_class(Path::new("/home/u//gvfs/smb-share:server=n,share=x/a")), None, "a doubled slash does not turn a plain folder into a mount");
        let out = "/run/user/1000/gvfs/../../../home/u/a";
        assert_eq!((gvfs_class(Path::new(out)), gvfs_root(Path::new(out))), (None, None), "a .. that climbs out of the mount root is not a mount path");
        // A link inside the share may point deeper, so the share a text names stands whatever its .. segments fold to.
        let left = "/run/user/1000/gvfs/smb-share:server=n,share=x/./../mtp:host=X/a";
        assert_eq!(gvfs_class(Path::new(left)), Some("phone"), "{left} left the share for the phone");
        assert_eq!(gvfs_root(Path::new(left)).as_deref(), Some(Path::new("/run/user/1000/gvfs/mtp:host=X")), "{left} roots at the phone");
        let out = "/run/user/1000/gvfs/smb-share:server=n,share=x/../../../home/u";
        assert_eq!((gvfs_class(Path::new(out)), gvfs_root(Path::new(out))), (None, None), "{out} climbed out of the mount root");
        let linked = "/run/user/1000/gvfs/smb-share:server=n,share=x/link/../../../..";
        assert_eq!(gvfs_class(Path::new(linked)), Some("network"), "{linked} names its share");
        assert_eq!(gvfs_root(Path::new(linked)).as_deref(), Some(Path::new("/run/user/1000/gvfs/smb-share:server=n,share=x")), "{linked} roots at its share");
    }
}
