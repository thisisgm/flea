use crate::backend::netfs;
use crate::mount_table::{self, Mount};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

pub(super) struct Mounts<'a>(BTreeMap<PathBuf, Mount<'a>>);

impl<'a> Mounts<'a> {
    pub(super) fn new(body: &'a str) -> Self {
        Self(
            mount_table::entries(body)
                .map(|mount| (mount.point.clone(), mount))
                .collect(),
        )
    }

    pub(super) fn has_root(&self) -> bool {
        self.0.contains_key(Path::new("/"))
    }

    pub(super) fn safe(&self, path: &Path) -> bool {
        !path.ancestors().any(|parent| {
            self.0.get(parent).is_some_and(|mount| {
                netfs::inotify_blind(mount.kind) || matches!(mount.kind, "autofs" | "autofs4")
            })
        })
    }

    // Defer to GIO from mountinfo alone whenever an unwatchable mount could hold Trash entries gvfsd-trash lists.
    pub(super) fn needs_gio(&self) -> bool {
        self.0.values().any(|mount| {
            !system_path(&mount.point)
                && local(mount.kind)
                && !system_fuse(mount.kind)
                && !self.safe(&mount.point)
        })
    }

    pub(super) fn cross_mount(&self, path: &Path) -> io::Result<bool> {
        if !self.safe(path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unwatchable Trash mount",
            ));
        }
        Ok(self.0.contains_key(path))
    }

    pub(super) fn topdirs(&self, home: &Path) -> Vec<&Path> {
        let home_points: HashSet<&Path> = [home.to_path_buf(), home.join("files")]
            .into_iter()
            .filter_map(|path| {
                path.ancestors()
                    .find_map(|at| self.0.get(at).map(|mount| mount.point.as_path()))
            })
            .collect();
        // Items are deduplicated by files-dir (dev, ino), so every local root, bind mount, and subvolume is admitted.
        self.0
            .values()
            .filter(|mount| {
                let served = mount.root == Path::new("/") || mount.source.starts_with("/dev/");
                let home_root =
                    mount.root == Path::new("/") && home_points.contains(mount.point.as_path());
                served
                    && !home_root
                    && local(mount.kind)
                    && !system_path(&mount.point)
                    && self.safe(&mount.point)
            })
            .map(|mount| mount.point.as_path())
            .collect()
    }
}

fn system_path(point: &Path) -> bool {
    point == Path::new("/")
        || point.starts_with("/dev")
        || point.starts_with("/proc")
        || point.starts_with("/sys")
        || (point.starts_with("/run") && !point.starts_with("/run/media"))
}

fn system_fuse(kind: &str) -> bool {
    matches!(
        kind,
        "fuse.gvfsd-fuse" | "fuse.portal" | "fuse.lxcfs" | "fuse.rofiles-fuse"
    )
}

fn local(kind: &str) -> bool {
    !matches!(
        kind,
        "autofs"
            | "autofs4"
            | "binfmt_misc"
            | "bpf"
            | "bdev"
            | "configfs"
            | "debugfs"
            | "devpts"
            | "devtmpfs"
            | "efivarfs"
            | "fusectl"
            | "hugetlbfs"
            | "mqueue"
            | "nsfs"
            | "overlay"
            | "pipefs"
            | "proc"
            | "pstore"
            | "ramfs"
            | "resctrl"
            | "rootfs"
            | "rpc_pipefs"
            | "securityfs"
            | "selinuxfs"
            | "smackfs"
            | "sockfs"
            | "sysfs"
            | "tmpfs"
            | "tracefs"
    ) && !kind.starts_with("cgroup")
}
