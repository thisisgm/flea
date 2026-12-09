use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn search_510_walk_skips_pseudo_submounts_and_allows_an_explicit_root() {
    let fixture = TestDir::new("search-510-mounts");
    let root = fixture.path();
    fixture.dir("proc");
    fixture.file("proc/process-probe", "");
    fixture.dir("sys");
    fixture.file("sys/device-probe", "");
    fixture.dir("home");
    fixture.file("home/regular-probe", "");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:3 / {0}/proc rw - proc proc rw\n3 1 0:4 / {0}/sys rw - sysfs sysfs rw\n4 1 0:5 / {0}/home rw - ext4 /dev/b rw\n",
        root.display()
    );
    let (index, dirs) = walk(root, false, false, &body, &WalkProbes::new());
    let mut paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!((dirs, paths.as_slice()), (2, ["home".into(), "home/regular-probe".into(), "proc".into(), "sys".into()].as_slice()));
    for (point, file) in [("proc", "process-probe"), ("sys", "device-probe")] {
        let (index, dirs) = walk(&root.join(point), false, false, &body, &WalkProbes::new());
        assert_eq!((dirs, index.len(), index.path(0).as_str()), (1, 1, file));
    }
}

#[test]
fn search_510_walk_keeps_mounted_children_of_autofs_maps() {
    let fixture = TestDir::new("search-510-autofs");
    fixture.dir("home/alice");
    fixture.file("home/alice/mounted-probe", "");
    fixture.dir("idle");
    fixture.file("idle/unmounted-probe", "");
    let root = fixture.path();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:3 / {0}/home rw - autofs autofs rw\n3 2 8:2 / {0}/home/alice rw - ext4 /dev/b rw\n4 1 0:4 / {0}/idle rw - autofs autofs rw\n",
        root.display()
    );
    let (index, dirs) = walk(root, false, false, &body, &WalkProbes::new());
    let mut paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!(dirs, 3);
    assert_eq!(paths, ["home", "home/alice", "home/alice/mounted-probe", "idle"]);
}

#[test]
fn search_510_walk_reads_a_directory_identity_only_once() {
    let fixture = TestDir::new("search-510-inode");
    let dir = fixture.dir("dir");
    fixture.file("dir/file", "");
    let alias = fixture.join("alias");
    std::os::unix::fs::symlink(&dir, &alias).unwrap();
    let reader = super::super::searchwalkread::Reader::new("");
    let probes = WalkProbes::new();
    assert_eq!(reader.read(&dir, false, false, &probes).unwrap().entries.len(), 1);
    assert!(reader.read(&alias, true, false, &probes).unwrap().entries.is_empty(), "the same open directory identity must not be read twice");
}
