use super::{gvfs_class, magic_is_network, resolve_in};
use crate::backend::{fsinfo, mountinfo, netfs};
use std::{io, path::Path};

fn mount_table() -> io::Result<String> {
    std::fs::read_to_string("/proc/self/mountinfo")
}

pub(in crate::backend) fn watch_class(path: &Path) -> Option<&'static str> {
    class_with(path, mount_table)
}

pub(in crate::backend) fn class_with(
    path: &Path,
    table: impl FnOnce() -> io::Result<String>,
) -> Option<&'static str> {
    if let Some(class) = gvfs_class(path) {
        return Some(class);
    }
    let body = table().ok()?;
    let path = resolve_in(path, &body)?;
    if let Some(class) = gvfs_class(&path) {
        return Some(class);
    }
    let kind = mountinfo::mount_type_in(&path, &body)?;
    if netfs::inotify_blind(&kind) || magic_is_network(fsinfo::magic_of(&path)?) {
        return Some("network");
    }
    Some("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn sshfs_needs_a_readable_mount_table_to_classify() {
        let path = Path::new("/mnt/sshfs/folder");
        let body =
            "1 0 0:30 / / rw - ext4 /dev/a rw\n2 1 0:40 / /mnt/sshfs rw - fuse.sshfs me@nas:/ rw\n";
        assert_eq!(
            class_with(path, || Err(io::Error::from_raw_os_error(libc::EMFILE))),
            None
        );
        assert_eq!(class_with(path, || Ok(body.to_owned())), Some("network"));
    }

    #[test]
    fn shared_mount_classifies_for_polling_without_changing_its_general_class() {
        let dir = TestDir::new("poll-virtiofs");
        let path = dir.path().canonicalize().unwrap();
        let body = format!(
            "1 0 0:30 / / rw - ext4 /dev/a rw\n2 1 0:40 / {} rw - virtiofs shared rw\n",
            path.display()
        );
        assert_eq!(class_with(&path, || Ok(body.clone())), Some("network"));
        assert_eq!(super::super::classify_in(&path, &body), "");
    }
}
