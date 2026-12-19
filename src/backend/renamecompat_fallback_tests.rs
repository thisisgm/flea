use super::*;
use crate::backend::testdir::TestDir;

const EACCES: i32 = 13;

#[test]
fn copy_fallback_scope_matches_each_measured_fuse_mount() {
    let d = TestDir::new("fuserenamescope");
    let file = d.file("file", "body");
    let directory = d.dir("directory");
    let rclone = format!(
        "1 0 0:1 / {} rw - fuse.rclone remote: rw\n",
        d.path().display()
    );
    let megafs = format!(
        "1 0 0:2 / {} rw - fuse.megafs megafs rw\n",
        d.path().display()
    );
    let ext4 = format!("1 0 8:1 / {} rw - ext4 /dev/a rw\n", d.path().display());
    for code in [EINVAL, ENOSYS, EOPNOTSUPP] {
        let error = io::Error::from_raw_os_error(code);
        assert!(
            needs_fuse_fallback_in(&directory, &error, &rclone),
            "{code}"
        );
        assert!(!needs_fuse_fallback_in(&file, &error, &rclone), "{code}");
        assert!(!needs_fuse_fallback_in(&directory, &error, &ext4), "{code}");
        for from in [&file, &directory] {
            assert_eq!(
                needs_fuse_fallback_in(from, &error, &megafs),
                code == EINVAL
            );
        }
    }
    for code in [
        EEXIST,
        EACCES,
        EPERM,
        libc::ENOENT,
        libc::EBUSY,
        libc::ENOTEMPTY,
        EIO,
        libc::ESTALE,
        EXDEV,
    ] {
        let error = io::Error::from_raw_os_error(code);
        assert!(
            !needs_fuse_fallback_in(&directory, &error, &rclone),
            "{code}"
        );
        assert!(
            !needs_fuse_fallback_in(&directory, &error, &megafs),
            "{code}"
        );
    }
}
#[test]
fn only_a_gvfs_webdav_eio_uses_the_copy_fallback() {
    let eio = io::Error::from_raw_os_error(EIO);
    let denied = io::Error::from_raw_os_error(EACCES);
    let dav = Path::new("/run/user/1000/gvfs/dav:host=slot,ssl=true/file");
    let sftp = Path::new("/run/user/1000/gvfs/sftp:host=slot/file");
    let local = Path::new("/tmp/gvfs/dav:host=fake/file");
    assert!(needs_gvfs_webdav_fallback(dav, &eio));
    assert!(!needs_gvfs_webdav_fallback(sftp, &eio));
    assert!(!needs_gvfs_webdav_fallback(local, &eio));
    assert!(!needs_gvfs_webdav_fallback(dav, &denied));
}
// Drive the WebDAV arm without a live FUSE mount.
#[test]
fn the_composed_predicate_answers_for_the_webdav_case() {
    let d = TestDir::new("composedfallback");
    assert!(needs_copy_fallback(
        Path::new("/run/user/1000/gvfs/dav:host=x,ssl=true/f"),
        &io::Error::from_raw_os_error(EIO)
    ));
    assert!(!needs_copy_fallback(d.path(), &io::Error::from_raw_os_error(EIO)));
    assert!(!needs_copy_fallback(d.path(), &io::Error::from_raw_os_error(EEXIST)));
}

#[test]
fn alternate_gvfs_webdav_uses_copy_fallback_without_accepting_local_lookalikes() {
    let error = io::Error::from_raw_os_error(EIO);
    super::super::gvfsroot::with_test_bridge("/home/u/bridge", || {
        for (path, expected) in [
            ("/home/u/bridge/dav:host=slot,ssl=true/notes", true),
            ("/home/u/bridge2/dav:host=slot,ssl=true/notes", false),
            ("/home/u/gvfs/dav:host=slot,ssl=true/notes", false),
            ("/home/u/bridge/smb-share:server=nas,share=x/dav:host=slot", false),
        ] {
            assert_eq!(needs_copy_fallback(Path::new(path), &error), expected, "{path}");
        }
    });
}
