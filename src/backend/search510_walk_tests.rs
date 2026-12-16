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
    assert_eq!(
        (dirs, paths.as_slice()),
        (
            2,
            [
                "home".into(),
                "home/regular-probe".into(),
                "proc".into(),
                "sys".into()
            ]
            .as_slice()
        )
    );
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
    assert_eq!(
        paths,
        [
            "home",
            "home/team",
            "home/team/alice",
            "home/team/alice-other",
            "home/team/alice/docs",
            "home/team/alice/docs/mounted-probe",
            "idle",
        ]
    );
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
    assert_eq!(
        paths,
        [
            "auto",
            "auto/mounted",
            "auto/mounted/mounted-probe",
            "auto/unmounted_key"
        ]
    );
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
    assert_eq!(probes.remote_reads.load(Ordering::Relaxed), 0);
}

#[test]
fn search_510_walk_bounds_reads_after_an_autofs_root_refreshes_to_nfs4() {
    let fixture = TestDir::new("search-510-triggered-nfs4");
    let root = fixture.dir("idle");
    fixture.dir("idle/photos/local/library");
    fixture.file("idle/photos/nfs-probe", "");
    fixture.file("idle/photos/local/library/local-probe", "");
    let gone = fixture.dir("idle/gone");
    let moved = fixture.join("moved");
    fixture.assert_contains(&gone);
    fixture.assert_contains(&moved);
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:3 / {} rw - autofs autofs rw\n",
        root.display()
    );
    let mounted = format!(
        concat!(
            "{0}3 2 0:50 / {1} rw - nfs4 server:/photos rw\n",
            "4 3 8:2 / {1}/photos/local rw - ext4 /dev/b rw\n",
        ),
        body,
        root.display()
    );
    let mut probes = WalkProbes::new();
    probes.mountinfo_refresh = Some(Box::new(move || {
        // A queued NFS child that disappears must report a read error instead of a local skip.
        std::fs::rename(&gone, &moved).unwrap();
        mounted.clone()
    }));
    let (index, dirs) = walk(&root, false, false, &body, &probes);
    let mut paths: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "gone",
            "photos",
            "photos/local",
            "photos/local/library",
            "photos/local/library/local-probe",
            "photos/nfs-probe",
        ]
    );
    assert_eq!(dirs, 4);
    // The initial autofs read is local. Both NFS children, the ext4 mount and its child use the bounded path.
    assert_eq!(probes.remote_reads.load(Ordering::Relaxed), 4);
    assert_eq!(index.partial, Some("unreadable"));
}

#[test]
fn search_510_autofs_session_uses_refreshed_mounts_for_tags_and_patches() {
    use crate::backend::iomount;
    use crate::backend::searchwalkhold::{is_delta, wait_landed, wait_walk_landed};
    use std::time::Duration;

    let fixture = TestDir::new("search-510-autofs-session");
    let root = fixture.dir("auto/photos");
    fixture.dir("auto/photos/child");
    let tagged = fixture.file("auto/photos/probe.txt", "");
    crate::backend::tags::write_names(&tagged, &["Red".into()]).unwrap();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:3 / {} rw - autofs autofs rw\n",
        root.parent().unwrap().display()
    );
    let mounted = format!(
        "{body}3 2 0:50 / {} rw - nfs4 server:/photos rw\n",
        root.display()
    );
    let scope = root.to_str().unwrap();
    let open = || {
        let refreshed = mounted.clone();
        let mut probes = WalkProbes::new();
        *probes.body.lock().unwrap() = Some(body.clone());
        probes.mountinfo_refresh = Some(Box::new(move || refreshed.clone()));
        let (parked, release) = probes.test_hold_walk_late_in("child");
        let (tx, rx) = crate::backend::events::channel();
        let session = Session::open_async_with_probes(scope, scope, false, tx, Arc::new(probes));
        parked.recv_timeout(Duration::from_secs(10)).unwrap();
        (session, rx, release)
    };

    let (mut patch, _, release) = open();
    assert!(patch.walking());
    let stuck = iomount::test_hold_stuck(root.clone());
    assert!(!patch.patch_open_dir(&tagged));
    drop(stuck);
    release.send(()).unwrap();
    assert!(
        iomount::is_remote(&patch.scope, &patch.body),
        "patch must adopt the NFS4 mount while the walk runs"
    );
    assert!(
        patch.pending_patches.is_empty(),
        "the stuck mount must refuse even the directory probe"
    );
    patch.join_walk();

    let (mut query, rx, release) = open();
    release.send(()).unwrap();
    wait_walk_landed(&rx, &query, Duration::from_secs(10), is_delta);
    iomount::mark_stuck(&root);
    query.tags.hold_read();
    let first = query.query(1, "tag:Red", 10).unwrap();
    query.tags.release_read();
    wait_landed(&rx, Duration::from_secs(10));
    iomount::clear_stuck(&root);
    assert!(first.walking);
    assert!(
        iomount::is_remote(&query.scope, &query.body),
        "query must adopt the NFS4 mount before the landing poll"
    );
    let retry = query.re_answer_now().unwrap();
    assert!(
        retry.walking,
        "the stuck mount must leave tag rows unread for retry"
    );
    assert!(retry.rows.is_empty());
    wait_landed(&rx, Duration::from_secs(10));
    assert_eq!(
        query.re_answer_now().unwrap().rows,
        [("probe.txt".into(), false, false)]
    );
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
    assert_eq!(reader.read(&dir, false, false, &probes).unwrap().len(), 1);
    assert!(
        reader.read(&alias, true, false, &probes).unwrap().len() == 0,
        "the same open directory identity must not be read twice"
    );
}
