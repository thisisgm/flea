use super::{entries, resolve_for_mount};
use crate::backend::netfs::inotify_blind;
use std::{
    cell::Cell,
    collections::HashMap,
    fs::File,
    os::fd::{AsRawFd, RawFd},
    path::Path,
};

const POLLPRI: i16 = 0x002;
const POLLERR: i16 = 0x008;
const POLLHUP: i16 = 0x010;
const POLLNVAL: i16 = 0x020;

/// Mount namespace change subscription shared by idle file and directory watchers.
#[derive(Default)]
pub struct MountWatch {
    file: Option<File>,
}

impl MountWatch {
    /// Poll only priority and error events. Mountinfo is always ready for POLLIN.
    pub const EVENTS: i16 = POLLPRI | POLLERR;

    /// Returns the descriptor and whether it was just opened. A negative descriptor needs retry.
    pub fn descriptor(&mut self) -> (RawFd, bool) {
        let opening = self.file.is_none();
        if opening {
            self.file = File::open("/proc/self/mountinfo").ok();
        }
        let fd = self.file.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        (fd, opening && fd >= 0)
    }

    /// Bits set by poll. A stale descriptor must be reopened on the next wait.
    pub fn changed(&mut self, events: i16) -> bool {
        if events & (POLLNVAL | POLLHUP) != 0 {
            self.file = None;
            return true;
        }
        events & Self::EVENTS != 0
    }
}

/// Whether inotify can observe writes at the resolved path or its nearest existing ancestor.
pub fn inotify_reliable(path: &Path) -> bool {
    let Ok(path) = std::path::absolute(path) else {
        return false;
    };
    std::fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .is_some_and(|body| reliable_in(&path, &body))
}

fn reliable_in(path: &Path, body: &str) -> bool {
    let mounts: HashMap<_, _> = entries(body)
        .map(|mount| (mount.point, mount.kind))
        .collect();
    let kind_at = |path: &Path| path.ancestors().find_map(|at| mounts.get(at).copied());
    let stopped_at_blind = Cell::new(false);
    let blind = |path: &Path| {
        let blind = kind_at(path).is_some_and(inotify_blind);
        stopped_at_blind.set(blind);
        blind
    };
    if mounts
        .get(Path::new("/"))
        .is_none_or(|kind| inotify_blind(kind))
    {
        return false;
    }
    resolve_for_mount(path, true, blind, |path| std::fs::read_link(path))
        .is_some_and(|path| !stopped_at_blind.get() && kind_at(&path).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn blind_or_missing_root_rejects_a_local_child_mount() {
        let dir = TestDir::new("keys-root-mount");
        let path = dir.path().canonicalize().unwrap();
        let child = format!("2 1 0:40 / {} rw - ext4 /dev/a rw\n", path.display());
        let blind = format!("1 0 0:30 / / rw - cifs //nas/root rw\n{child}");
        assert!(!reliable_in(&path, &blind));
        assert!(!reliable_in(&path, &child));
        let local_root = "1 0 0:30 / / rw - ext4 /dev/root rw\n";
        assert!(reliable_in(&path, &format!("{local_root}{child}")));
        let blind_child = child.replace("ext4 /dev/a", "cifs //nas/child");
        assert!(!reliable_in(&path, &format!("{local_root}{blind_child}")));
    }

    #[test]
    fn dangling_file_symlink_uses_the_target_ancestor_mount() {
        let dir = TestDir::new("keys-remote-link");
        let share = dir.dir("share").canonicalize().unwrap();
        let link = dir.path().join("keys.toml");
        std::os::unix::fs::symlink(share.join("missing/keys.toml"), &link).unwrap();
        let body = format!(
            "1 0 0:30 / / rw - ext4 /dev/a rw\n2 1 0:40 / {} rw - cifs //nas/share rw\n",
            share.display()
        );
        assert!(!reliable_in(&link, &body));
        assert!(reliable_in(&dir.path().join("missing/keys.toml"), &body));
    }
}
