//! GVFS bridge paths from the session layout and the kernel's mount table.
use crate::bytename::ExactText as _;
use crate::mount_table::{self, MountWatch};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
struct Bridges {
    watch: MountWatch,
    roots: Vec<String>,
}

fn roots_in(mountinfo: &str) -> Vec<String> {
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

impl Bridges {
    fn refresh(&mut self) {
        let (fd, opened) = self.watch.descriptor();
        let mut poll = libc::pollfd {
            fd,
            events: MountWatch::EVENTS,
            revents: 0,
        };
        // Mountinfo signals a change without probing the bridge or any share.
        let ready = unsafe { libc::poll(&mut poll, 1, 0) };
        if opened || fd < 0 || ready < 0 || self.watch.changed(poll.revents) {
            let table = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            self.roots = roots_in(&table);
        }
    }
}

pub fn split_standard<'a>(text: &'a str, run_user: &str) -> Option<(&'a str, &'a str)> {
    let (user, _) = text.strip_prefix(run_user)?.split_once('/')?;
    if user.is_empty() {
        return None;
    }
    let end = run_user.len() + user.len() + "/gvfs".len();
    let (root, _) = text.split_at_checked(end)?;
    if !root.ends_with("/gvfs") {
        return None;
    }
    split_at_root(text, root)
}

fn split_at_root<'a>(text: &'a str, root: &str) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(root)?.strip_prefix('/')?;
    Some((&text[..root.len() + 1], rest))
}

pub fn split_in<'a>(text: &'a str, roots: &[String]) -> Option<(&'a str, &'a str)> {
    roots.iter().find_map(|root| split_at_root(text, root))
}

/// Split the path into the bridge directory (including the slash) and the path within it.
pub fn split(text: &str) -> Option<(&str, &str)> {
    if let Some(found) = split_standard(text, "/run/user/") {
        return Some(found);
    }
    if !text.starts_with('/') {
        return None;
    }
    if let Some(runtime) = crate::userfile::env_dir("XDG_RUNTIME_DIR") {
        if let Some(found) = split_at_root(text, &runtime.join("gvfs").exact_text()) {
            return Some(found);
        }
    }
    static BRIDGES: LazyLock<Mutex<Bridges>> = LazyLock::new(|| Mutex::new(Bridges::default()));
    let mut cache = BRIDGES.lock().unwrap_or_else(|error| error.into_inner());
    cache.refresh();
    split_in(text, &cache.roots)
}

pub fn names_share(name: &str) -> bool {
    name.split_once(':').is_some_and(|(kind, _)| {
        !kind.is_empty() && kind.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// Return the path through a named share, for the rail and path aliases.
pub fn share(text: &str) -> Option<&str> {
    share_from(text, split(text)?)
}

fn share_from<'a>(text: &'a str, (root, relative): (&str, &str)) -> Option<&'a str> {
    let name = relative.split('/').next()?;
    names_share(name).then(|| &text[..root.len() + name.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternate_roots_come_from_the_mounted_filesystem_and_keep_path_boundaries() {
        let body = concat!(
            "1 0 0:12 / /home/u/My\\040Bridge rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
            "2 0 0:13 / /home/u/gvfs rw - ext4 /dev/disk rw\n",
            "3 0 0:14 / /other rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
            "4 3 0:15 / /other rw - tmpfs tmpfs rw\n",
        );
        let roots = roots_in(body);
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
