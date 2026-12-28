//! GVFS bridge paths from the session layout and the kernel's mount table.
use crate::bytename::ExactText as _;
use crate::mount_table::{self, MountWatch};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, OnceLock, RwLock};

const MOUNTINFO: &str = "/proc/self/mountinfo";
static ROOTS: RootSnapshot = RootSnapshot::new();

struct RootSnapshot {
    roots: RwLock<Option<Vec<String>>>,
    failed: AtomicBool,
}

impl RootSnapshot {
    const fn new() -> Self {
        Self {
            roots: RwLock::new(None),
            failed: AtomicBool::new(false),
        }
    }
}

// Sample input: "1 0 0:12 / /home/u/bridge rw - fuse.gvfsd-fuse gvfsd-fuse rw".
pub fn roots_from_mountinfo(mountinfo: &str) -> Vec<String> {
    let mut mounts = std::collections::HashMap::new();
    for mount in mount_table::entries(mountinfo) {
        if mount.point.is_absolute() && mount.point != Path::new("/") {
            mounts.insert(mount.point, mount.kind);
        }
    }
    let mut roots: Vec<_> = mounts
        .into_iter()
        .filter(|(_, kind)| is_bridge_type(kind))
        .map(|(point, _)| point.exact_text().into_owned())
        .collect();
    roots.sort_unstable_by_key(|root| std::cmp::Reverse(root.len()));
    roots
}

pub(crate) fn is_bridge_type(kind: &str) -> bool {
    kind.eq_ignore_ascii_case("fuse.gvfsd-fuse")
}

/// Start discovery before the window needs its first path classification.
pub fn start_discovery() {
    static START: Once = Once::new();
    START.call_once(|| {
        let worker = std::thread::Builder::new()
            .name("flea-gvfs-roots".into())
            .spawn(|| {
                if let Err(error) = watch_roots() {
                    watch_failed(&ROOTS, error);
                }
            });
        if let Err(error) = worker {
            watch_failed(&ROOTS, error);
        }
    });
}

fn watch_failed(snapshot: &RootSnapshot, error: io::Error) {
    let mut slot = snapshot
        .roots
        .write()
        .unwrap_or_else(|error| error.into_inner());
    let already_failed = snapshot.failed.swap(true, Ordering::Relaxed);
    *slot = None;
    drop(slot);
    if !already_failed {
        eprintln!("flea: GVFS mount watcher for {MOUNTINFO} unavailable: {error}");
    }
}

fn watch_roots() -> io::Result<()> {
    #[cfg(not(unix))]
    {
        return Ok(());
    }
    #[cfg(unix)]
    {
        let mut watch = MountWatch::default();
        loop {
            let (fd, _) = watch.descriptor();
            if fd < 0 {
                return Err(io::Error::other("could not open /proc/self/mountinfo"));
            }
            let table = crate::mount_table::read()?;
            let roots = roots_from_mountinfo(&table);
            *ROOTS.roots.write().unwrap_or_else(|error| error.into_inner()) = Some(roots);
            let mut poll = libc::pollfd {
                fd,
                events: MountWatch::EVENTS,
                revents: 0,
            };
            loop {
                // SAFETY: &mut poll points to one writable pollfd. MountWatch owns fd for the call.
                let ready = unsafe { libc::poll(&mut poll, 1, -1) };
                if ready < 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(error);
                }
                if watch.changed(poll.revents) {
                    break;
                }
            }
        }
    }
}

// Sample input: "/run/user/1000/gvfs/mtp:host=pixel/a" with prefix "/run/user/".
pub fn split_standard<'a>(text: &'a str, run_user: &str) -> Option<(&'a str, &'a str)> {
    let (user, _) = text.strip_prefix(run_user)?.split_once('/')?;
    if user.is_empty() || !user.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let end = run_user.len() + user.len() + "/gvfs".len();
    let (root, _) = text.split_at_checked(end)?;
    if !root.ends_with("/gvfs") {
        return None;
    }
    split_at_root(text, root)
}

// Sample input: "/home/u/bridge/dav:host=slot" with root "/home/u/bridge".
fn split_at_root<'a>(text: &'a str, root: &str) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(root)?.strip_prefix('/')?;
    Some((&text[..root.len() + 1], rest))
}

// Sample input: roots ["/home/u/bridge"] match "/home/u/bridge/dav:host=slot".
pub fn split_in<'a>(text: &'a str, roots: &[String]) -> Option<(&'a str, &'a str)> {
    roots.iter().find_map(|root| split_at_root(text, root))
}

// Sample input: "/session/runtime/gvfs/mtp:host=pixel" under "/session/runtime".
fn split_session(text: &str) -> Option<(&str, &str)> {
    static RUNTIME: OnceLock<Option<String>> = OnceLock::new();
    split_standard(text, "/run/user/").or_else(|| {
        let runtime = RUNTIME.get_or_init(|| {
            crate::userfile::env_dir("XDG_RUNTIME_DIR")
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("gvfs").exact_text().into_owned())
        });
        split_at_root(text, runtime.as_deref()?)
    })
}

fn cached_split(text: &str, read_live: impl FnOnce() -> Option<String>) -> Option<(&str, &str)> {
    if !text.starts_with('/') {
        return None;
    }
    start_discovery();
    split_from_snapshot(text, &ROOTS, read_live)
}

fn split_from_snapshot<'a>(
    text: &'a str,
    snapshot: &RootSnapshot,
    read_live: impl FnOnce() -> Option<String>,
) -> Option<(&'a str, &'a str)> {
    {
        let slot = snapshot
            .roots
            .read()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(roots) = slot.as_deref() {
            return split_in(text, roots);
        }
    }
    let table = read_live()?;
    let roots = roots_from_mountinfo(&table);
    if snapshot.failed.load(Ordering::Relaxed) {
        return split_in(text, &roots);
    }
    let mut slot = snapshot
        .roots
        .write()
        .unwrap_or_else(|error| error.into_inner());
    // Failure and watcher publication can race the live read.
    if snapshot.failed.load(Ordering::Relaxed) {
        return split_in(text, &roots);
    }
    split_in(text, slot.get_or_insert(roots))
}

/// Split a bridge path into its root (with the trailing slash) and its relative path.
/// Sample input: "/session/runtime/gvfs/mtp:host=pixel" under "/session/runtime".
pub fn split(text: &str) -> Option<(&str, &str)> {
    split_session(text).or_else(|| cached_split(text, || None))
}

/// Worker lookups read mountinfo when the background watch has no snapshot.
/// Sample input: "/home/u/bridge/dav:host=slot" on a mounted bridge.
pub fn split_on_worker(text: &str) -> Option<(&str, &str)> {
    split_session(text).or_else(|| cached_split(text, || crate::mount_table::read().ok()))
}

/// Classify against a caller's mount namespace snapshot.
/// Sample input: "/home/u/bridge/dav:host=slot" and a GVFS mount at "/home/u/bridge".
pub fn split_with_mountinfo<'a>(text: &'a str, mountinfo: &str) -> Option<(&'a str, &'a str)> {
    split_session(text).or_else(|| split_in(text, &roots_from_mountinfo(mountinfo)))
}

// Sample input: "smb-share:server=nas,share=data" names an SMB share.
pub fn names_share(name: &str) -> bool {
    name.split_once(':').is_some_and(|(kind, _)| {
        !kind.is_empty()
            && kind
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// True when nothing in the path can be a mounted share, so no mount table has to be read to know it is local.
/// Every folder a bridge shows directly under its root is named like a share.
/// Sample input: "/home/u/Pictures" is local, "/home/u/bridge/dav:host=slot" may not be.
pub fn plainly_local(text: &str) -> bool {
    text.starts_with('/') && split_session(text).is_none() && !text.split('/').any(names_share)
}

/// Return the path through a named share, for the rail and path aliases.
/// Sample input: "/home/u/bridge/dav:host=slot/notes" returns the path through "dav:host=slot".
pub fn share(text: &str) -> Option<&str> {
    share_from(text, split(text)?)
}

// Sample input: "/home/u/bridge/dav:host=slot/notes" gives "/home/u/bridge/dav:host=slot".
fn share_from<'a>(text: &'a str, (root, relative): (&str, &str)) -> Option<&'a str> {
    let name = relative.split('/').next()?;
    names_share(name).then(|| &text[..root.len() + name.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_cold_read_seeds_snapshot_while_watch_is_healthy() {
        let snapshot = RootSnapshot::new();
        let path = "/bridge/mtp:host=phone";
        let table = "1 0 0:12 / /bridge rw - fuse.gvfsd-fuse gvfsd-fuse rw\n";
        let expected = Some(("/bridge/", "mtp:host=phone"));
        assert_eq!(
            split_from_snapshot(path, &snapshot, || Some(table.into())),
            expected,
        );
        assert_eq!(
            split_from_snapshot(path, &snapshot, || panic!("the worker seeded the snapshot")),
            expected,
        );
    }

    #[test]
    fn failed_watch_discards_cached_roots_and_workers_read_live() {
        let snapshot = RootSnapshot::new();
        *snapshot.roots.write().unwrap() = Some(vec!["/old-bridge".into()]);
        let old = "/old-bridge/mtp:host=phone";
        let new = "/new-bridge/mtp:host=phone";
        assert_eq!(
            split_from_snapshot(old, &snapshot, || panic!("the watcher has a snapshot")),
            Some(("/old-bridge/", "mtp:host=phone")),
        );

        watch_failed(&snapshot, io::Error::other("test watcher failure"));
        let table = "1 0 0:12 / /new-bridge rw - fuse.gvfsd-fuse gvfsd-fuse rw\n";
        assert_eq!(split_from_snapshot(old, &snapshot, || None), None);
        assert_eq!(
            split_from_snapshot(new, &snapshot, || Some(table.into())),
            Some(("/new-bridge/", "mtp:host=phone")),
        );
        assert_eq!(split_from_snapshot(new, &snapshot, || Some(String::new())), None);
    }

    #[test]
    fn only_a_path_that_names_no_share_is_plainly_local() {
        for local in ["/", "/home/u/Pictures", "/home/u/a b/:x", "/mnt/12 30: notes"] {
            assert!(plainly_local(local), "{local}");
        }
        for unsure in [
            "/run/user/1000/gvfs/smb-share:server=nas,share=data",
            "/run/user/1000/gvfs/anything",
            "/home/u/bridge/dav:host=slot/notes",
            "/home/u/backup:old",
            "relative/path",
        ] {
            assert!(!plainly_local(unsure), "{unsure}");
        }
    }

    #[test]
    fn alternate_roots_come_from_the_mounted_filesystem_and_keep_path_boundaries() {
        let body = concat!(
            "1 0 0:12 / /home/u/My\\040Bridge rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
            "2 0 0:13 / /home/u/gvfs rw - ext4 /dev/disk rw\n",
            "3 0 0:14 / /other rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
            "4 3 0:15 / /other rw - tmpfs tmpfs rw\n",
        );
        let roots = roots_from_mountinfo(body);
        let path = "/home/u/My Bridge/smb-share:server=nas,share=data/photos";
        assert_eq!(roots, ["/home/u/My Bridge"]);
        assert_eq!(
            share_from(path, split_in(path, &roots).unwrap()),
            Some("/home/u/My Bridge/smb-share:server=nas,share=data"),
        );
        assert!(split_in("/home/u/My Bridge2/mtp:host=Phone", &roots).is_none());
        assert!(split_in("/home/u/gvfs/mtp:host=Phone", &roots).is_none());
    }
}
