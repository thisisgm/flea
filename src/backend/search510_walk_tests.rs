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
    fixture.dir("home/team/alice/docs");
    fixture.file("home/team/alice/docs/mounted-probe", "");
    fixture.dir("home/team/alice-other");
    fixture.file("home/team/alice-other/unmounted-probe", "");
    fixture.dir("idle/key");
    fixture.file("idle/unmounted-probe", "");
    fixture.file("idle/key/unmounted-probe", "");
    let root = fixture.path();
    let body = format!(
        concat!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n",
            "2 1 0:3 / {0}/home rw - autofs autofs rw\n",
            "3 2 8:2 / {0}/home/team/alice rw - ext4 /dev/b rw\n",
            "4 1 0:4 / {0}/idle rw - autofs autofs rw\n",
        ),
        root.display()
    );
    let (index, dirs) = walk(root, false, false, &body, &WalkProbes::new());
    let mut paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!(dirs, 5);
    assert_eq!(paths, [
        "home", "home/team", "home/team/alice", "home/team/alice-other", "home/team/alice/docs",
        "home/team/alice/docs/mounted-probe", "idle",
    ]);
    let still_autofs = body.clone();
    let mut probes = WalkProbes::new();
    probes.mountinfo_refresh = Some(Box::new(move || still_autofs.clone()));
    let (index, dirs) = walk(&root.join("idle"), false, false, &body, &probes);
    let mut paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!(paths, ["key", "unmounted-probe"]);
    assert_eq!(probes.opened.load(Ordering::Relaxed), 1);
    assert_eq!(dirs, 1);
}

#[test]
fn search_510_walk_never_opens_unmounted_autofs_keys() {
    let fixture = TestDir::new("search-510-autofs-keys");
    fixture.dir("auto/mounted");
    fixture.file("auto/mounted/mounted-probe", "");
    fixture.dir("auto/unmounted_key");
    fixture.file("auto/unmounted_key/unmounted-probe", "");
    let root = fixture.path();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:3 / {0}/auto rw - autofs autofs rw\n3 2 8:2 / {0}/auto/mounted rw - ext4 /dev/b rw\n",
        root.display()
    );
    let probes = WalkProbes::new();
    let (index, dirs) = walk(root, false, false, &body, &probes);
    let mut paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!(paths, ["auto", "auto/mounted", "auto/mounted/mounted-probe", "auto/unmounted_key"]);
    assert_eq!(probes.opened.load(Ordering::Relaxed), 3);
    assert_eq!(dirs, 3);
}

#[test]
fn search_510_walk_refreshes_mountinfo_after_opening_an_autofs_root() {
    let fixture = TestDir::new("search-510-triggered-autofs");
    let root = fixture.dir("idle/photos");
    fixture.file("idle/photos/probe.txt", "");
    let root = root.parent().unwrap();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:3 / {} rw - autofs autofs rw\n",
        root.display()
    );
    let mounted = format!("{body}3 2 8:2 / {} rw - ext4 /dev/b rw\n", root.display());
    let refreshes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&refreshes);
    let mut probes = WalkProbes::new();
    probes.mountinfo_refresh = Some(Box::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
        mounted.clone()
    }));
    let (index, dirs) = walk(root, false, false, &body, &probes);
    let paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    assert_eq!(paths, ["photos", "photos/probe.txt"]);
    assert_eq!(dirs, 2);
    assert_eq!(refreshes.load(Ordering::Relaxed), 1);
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
