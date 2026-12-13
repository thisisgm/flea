use super::{entries, resolve_for_mount};
use crate::backend::netfs::inotify_blind;
use std::{cell::Cell, collections::HashMap, path::Path};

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
