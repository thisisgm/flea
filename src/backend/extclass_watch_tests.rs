use super::*;
use crate::backend::testdir::TestDir;

const LOCAL: &str = "1 0 0:30 / / rw - ext4 /dev/a rw\n";
const EXT4_SUPER_MAGIC: i64 = 0xEF53;

fn plain_path(_: &Path, _: &str) -> io::Result<PathBuf> {
    Err(io::ErrorKind::InvalidInput.into())
}

#[test]
fn sshfs_needs_a_readable_mount_table_to_classify() {
    let path = Path::new("/fixture/sshfs/folder");
    let body = format!("{LOCAL}2 1 0:40 / /fixture/sshfs rw - fuse.sshfs me@nas:/ rw\n");
    let no_magic = |_: &Path| panic!("classification must not probe the remote path");
    assert_eq!(
        classify_with_probes(
            path,
            || Err(io::Error::from_raw_os_error(libc::EMFILE)),
            plain_path,
            no_magic,
        ),
        None
    );
    assert_eq!(
        classify_with_probes(path, || Ok(body), plain_path, no_magic),
        Some("network")
    );
}

#[test]
fn watch_class_parks_only_after_confirming_a_local_path() {
    let path = Path::new("/fixture/folder");
    assert_eq!(
        classify_with_probes(
            path,
            || Ok(LOCAL.into()),
            plain_path,
            |_| { Some(EXT4_SUPER_MAGIC) }
        ),
        Some("")
    );
    assert_eq!(
        classify_with_probes(
            path,
            || Ok(LOCAL.into()),
            |_, _| Err(io::ErrorKind::NotFound.into()),
            |_| panic!("an unresolved path must not reach statfs"),
        ),
        None
    );
    assert_eq!(
        classify_with_probes(
            path,
            || Ok(String::new()),
            plain_path,
            |_| { panic!("a missing mount entry must not reach statfs") }
        ),
        None
    );
    assert_eq!(
        classify_with_probes(path, || Ok(LOCAL.into()), plain_path, |_| None),
        None
    );
}

#[test]
fn shared_mount_classifies_for_polling_without_changing_its_general_class() {
    let dir = TestDir::new("poll-virtiofs");
    let path = dir.path().canonicalize().unwrap();
    let body = format!(
        "{LOCAL}2 1 0:40 / {} rw - virtiofs shared rw\n",
        path.display()
    );
    assert_eq!(class_with(&path, || Ok(body.clone())), Some("network"));
    assert_eq!(super::super::classify_in(&path, &body), "");
}

#[test]
fn classify_with_probes_uses_raw_mount_lookup_without_rewalking_links() {
    use std::os::unix::fs::symlink;
    let dir = TestDir::new("poll-probe-raw");
    let remote = dir.dir("remote");
    let link = dir.join("link");
    symlink(&remote, &link).unwrap();
    let body = format!("{LOCAL}2 1 0:40 / {} rw - fuse.sshfs me@nas:/ rw\n", remote.display());
    mountinfo::test_reset_link_reads();
    let class = classify_with_probes(
        &link,
        || Ok(body),
        plain_path,
        |_| Some(EXT4_SUPER_MAGIC),
    );
    assert!(
        mountinfo::test_link_reads().is_empty(),
        "classify_with_probes must not re-walk resolved path via std::fs::read_link: {:?}",
        mountinfo::test_link_reads()
    );
    assert_eq!(class, Some(""));
}

#[test]
fn class_with_paths_arms_parents_without_mountinfo_read_link_rewalks() {
    let dir = TestDir::new("poll-arm-raw");
    let sub = dir.dir("sub");
    let leaf = sub.join("leaf");
    std::fs::create_dir(&leaf).unwrap();
    let path = leaf.canonicalize().unwrap();
    mountinfo::test_reset_link_reads();
    let mut watch = None;
    let class = class_with_paths(&path, || Ok(LOCAL.into()), &mut watch);
    assert!(
        mountinfo::test_link_reads().is_empty(),
        "class_with_paths must check parent mount lexically before arming: {:?}",
        mountinfo::test_link_reads()
    );
    assert_eq!(class, Some(""));
    assert!(watch.is_some());
}
