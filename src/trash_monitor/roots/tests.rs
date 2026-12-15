use super::*;
use crate::backend::testdir::TestDir;
use crate::mount_table;
use crate::trash_monitor::{Next, Watch};
use std::cell::Cell;
use std::os::unix::fs::{symlink, PermissionsExt};

const _: () = {
    assert!(INOTIFY_HEADER_BYTES == size_of::<libc::inotify_event>());
};

fn mount(point: &Path, device: &str, root: &str, kind: &str) -> String {
    format!(
        "2 1 {device} {root} {} rw - {kind} /dev/test rw\n",
        point.display()
    )
}

fn host_mount_body(fixture: &TestDir) -> String {
    let mut body = mount(Path::new("/"), "8:1", "/", "ext4");
    let actual = fs::read_to_string("/proc/self/mountinfo").unwrap();
    for entry in
        mount_table::entries(&actual).filter(|entry| fixture.path().starts_with(&entry.point))
    {
        body.push_str(&mount(&entry.point, entry.device, "/", entry.kind));
    }
    body
}

#[test]
fn topdirs_admit_bind_mounts_and_same_device_btrfs_subvolumes_while_skipping_pseudo_mounts() {
    let mut body = mount(Path::new("/"), "0:27", "/@", "btrfs");
    body.push_str(&mount(Path::new("/home"), "0:27", "/@home", "btrfs"));
    body.push_str(&mount(Path::new("/mnt/sub1"), "0:27", "/@sub1", "btrfs"));
    body.push_str(&mount(Path::new("/mnt/sub2"), "0:27", "/@sub2", "btrfs"));
    body.push_str(&mount(Path::new("/mnt/disk"), "8:2", "/", "ext4"));
    body.push_str(&mount(
        Path::new("/mnt/bind-only"),
        "8:2",
        "/some/subdir",
        "ext4",
    ));
    body.push_str(&mount(Path::new("/mnt/whole-alias"), "8:2", "/", "ext4"));
    body.push_str(&mount(Path::new("/run/media/test/usb"), "8:3", "/", "vfat"));
    body.push_str(&mount(
        Path::new("/run/user/1000/gvfs"),
        "0:40",
        "/",
        "fuse.gvfsd-fuse",
    ));
    body.push_str(&mount(
        Path::new("/run/user/1000/doc"),
        "0:41",
        "/",
        "fuse.portal",
    ));
    body.push_str(&mount(
        Path::new("/proc/sys/fs/binfmt_misc"),
        "0:42",
        "/",
        "autofs",
    ));
    for (index, kind) in ["proc", "cgroup2", "tmpfs", "overlay"]
        .into_iter()
        .enumerate()
    {
        let point = format!("/mnt/{kind}");
        body.push_str(&mount(Path::new(&point), &format!("0:{index}"), "/", kind));
    }
    let mounts = Mounts::new(&body);
    assert!(!mounts.needs_gio());
    let topdirs = mounts.topdirs(Path::new("/home/test/Trash"));
    assert!(topdirs.contains(&Path::new("/mnt/sub1")));
    assert!(topdirs.contains(&Path::new("/mnt/sub2")));
    assert!(topdirs.contains(&Path::new("/mnt/disk")));
    assert!(topdirs.contains(&Path::new("/mnt/bind-only")));
    assert!(topdirs.contains(&Path::new("/mnt/whole-alias")));
    assert!(topdirs.contains(&Path::new("/run/media/test/usb")));
    assert!(!topdirs.contains(&Path::new("/")));
    assert!(!topdirs.contains(&Path::new("/run/user/1000/gvfs")));
    assert!(!topdirs.contains(&Path::new("/run/user/1000/doc")));
    assert!(!topdirs.contains(&Path::new("/proc/sys/fs/binfmt_misc")));

    let mut separate_home = mount(Path::new("/"), "8:1", "/", "ext4");
    separate_home.push_str(&mount(Path::new("/home"), "8:9", "/", "ext4"));
    separate_home.push_str(&mount(
        Path::new("/mnt/home-bind"),
        "8:9",
        "/shared",
        "ext4",
    ));
    let separate = Mounts::new(&separate_home);
    let separate_topdirs = separate.topdirs(Path::new("/home/test/Trash"));
    assert!(!separate_topdirs.contains(&Path::new("/home")));
    assert!(separate_topdirs.contains(&Path::new("/mnt/home-bind")));
}

#[test]
fn unsafe_trashable_mounts_require_gio_without_opening_them() {
    let fixture = TestDir::new("trash-monitor-unsafe-mounts");
    let home = fixture.join("data/Trash");
    item(&home, "kept");
    let base = host_mount_body(&fixture);
    assert_eq!(count(&home, &base), 1);

    for (point, kind) in [
        ("/run/media/test/ntfs", "fuseblk"),
        ("/mnt/sshfs", "fuse.sshfs"),
        ("/mnt/pool", "fuse.mergerfs"),
        ("/mnt/nfs", "nfs"),
        ("/mnt/nfs4", "nfs4"),
        ("/mnt/cifs", "cifs"),
        ("/mnt/smb", "smb3"),
        ("/mnt/vm", "virtiofs"),
    ] {
        let mut body = base.clone();
        body.push_str(&mount(Path::new(point), "0:99", "/", kind));
        let mounts = Mounts::new(&body);
        assert!(!mounts.safe(Path::new(point)), "{kind} is not safe");
        assert!(mounts.needs_gio(), "{kind} requires GIO handover");
        assert_eq!(scan_error(&home, &body).kind(), io::ErrorKind::Unsupported);
    }

    let mut nested = base.clone();
    nested.push_str(&mount(Path::new("/mnt/auto"), "0:98", "/", "autofs"));
    assert!(!Mounts::new(&nested).needs_gio());
    nested.push_str(&mount(Path::new("/mnt/auto/inner"), "8:44", "/", "ext4"));
    assert!(!Mounts::new(&nested).safe(Path::new("/mnt/auto/inner")));
    assert!(Mounts::new(&nested).needs_gio());

    let mut system_only = base;
    system_only.push_str(&mount(
        Path::new("/run/user/1000/gvfs"),
        "0:91",
        "/",
        "fuse.gvfsd-fuse",
    ));
    system_only.push_str(&mount(
        Path::new("/run/user/1000/doc"),
        "0:92",
        "/",
        "fuse.portal",
    ));
    system_only.push_str(&mount(
        Path::new("/var/lib/lxcfs"),
        "0:93",
        "/",
        "fuse.lxcfs",
    ));
    assert!(!Mounts::new(&system_only).needs_gio());
    assert_eq!(count(&home, &system_only), 1);
}

#[test]
fn symlinked_home_trash_chain_errors_for_gio_fallback() {
    let fixture = TestDir::new("trash-monitor-home-symlink");
    let body = host_mount_body(&fixture);
    let target = fixture.join("real-trash");
    item(&target, "entry");

    let home_link = fixture.join("link-trash/Trash");
    fs::create_dir_all(home_link.parent().unwrap()).unwrap();
    symlink(&target, &home_link).unwrap();
    let error = scan_error(&home_link, &body);
    assert_eq!(error.raw_os_error(), Some(fd::ELOOP));

    let files_link_home = fixture.join("link-files/Trash");
    fs::create_dir_all(&files_link_home).unwrap();
    symlink(target.join("files"), files_link_home.join("files")).unwrap();
    let error = scan_error(&files_link_home, &body);
    assert_eq!(error.raw_os_error(), Some(fd::ELOOP));

    let info_link_home = fixture.join("link-info/Trash");
    fs::create_dir_all(info_link_home.join("files")).unwrap();
    fs::create_dir_all(target.join("info")).unwrap();
    symlink(target.join("info"), info_link_home.join("info")).unwrap();
    let error = scan_error(&info_link_home, &body);
    assert_eq!(error.raw_os_error(), Some(fd::ELOOP));
}

fn scan_error(home: &Path, body: &str) -> io::Error {
    match Watches::new().unwrap().scan(home, body, &|| false) {
        Err(ScanError::Io(error)) => error,
        _ => panic!("expected a Trash scan I/O error"),
    }
}

#[test]
fn duplicate_files_directories_deduplicate_by_device_and_inode() {
    let fixture = TestDir::new("trash-monitor-dedupe");
    let root = fixture.join("Trash");
    item(&root, "one");
    let dir = fd::directory(None, root.as_os_str(), true).unwrap();
    let mut watches = Watches::new().unwrap();
    let mut contents = Contents::default();
    watches.trash(&dir, None, &mut contents, &|| false).unwrap();
    watches.trash(&dir, None, &mut contents, &|| false).unwrap();
    assert_eq!(contents.items.values().sum::<u64>(), 1);
}

fn item(root: &Path, name: &str) {
    fs::create_dir_all(root.join("files")).unwrap();
    fs::write(root.join("files").join(name), "").unwrap();
}

fn count(home: &Path, body: &str) -> u64 {
    Watches::new()
        .unwrap()
        .scan(home, body, &|| false)
        .unwrap()
        .count()
}

#[test]
fn counting_stops_before_fetching_the_next_entry() {
    let fixture = TestDir::new("trash-monitor-cancel-entries");
    item(fixture.path(), "one");
    item(fixture.path(), "two");
    let stopped = Cell::new(false);
    let entries = fs::read_dir(fixture.join("files")).unwrap().inspect(|_| {
        assert!(
            !stopped.replace(true),
            "read another entry after cancellation"
        );
    });
    assert!(matches!(
        count_entries(entries, &|| stopped.get()),
        Err(ScanError::Stopped)
    ));
}

#[test]
fn stopping_in_a_secondary_volume_abandons_the_scan() {
    let fixture = TestDir::new("trash-monitor-cancel-volumes");
    let home = fixture.join("data/Trash");
    item(&home, "home");
    let mut body = host_mount_body(&fixture);
    let probes = Cell::new(0);
    Watches::new()
        .unwrap()
        .scan(&home, &body, &|| {
            probes.set(probes.get() + 1);
            false
        })
        .unwrap();
    // The home-only scan's final probe becomes the first volume's entry probe.
    let first_volume = probes.get();
    let uid = crate::ipc::endpoint::uid();
    for name in ["volume-a", "volume-b"] {
        let top = fixture.join(name);
        let trash = top.join(format!(".Trash-{uid}"));
        item(&trash, "one");
        item(&trash, "two");
        body.push_str(&mount(&top, "8:2", "/", "ext4"));
    }
    let mounts = fixture.file("mountinfo", &body);
    let mut input = File::open(&mounts).unwrap();
    let (mut watch, stop, count) = Watch::open(home.clone(), File::open(mounts).unwrap()).unwrap();
    assert_eq!(count, 5);

    probes.set(0);
    let scan = Watch::scan(&home, &mut input, &|| {
        assert!(
            !stop.is_stopped(),
            "scanned another path after cancellation"
        );
        probes.set(probes.get() + 1);
        // The outer scan adds one probe. Stop before the first volume's second entry.
        if probes.get() == first_volume + 6 {
            stop.wake();
        }
        stop.is_stopped()
    });
    assert!(matches!(scan, Err(ScanError::Stopped)));
    assert_eq!(watch.next_count().unwrap(), Next::Stopped);
}

#[test]
fn topdir_trash_checks_sticky_bit_ownership_and_links_and_counts_both_layouts() {
    let fixture = TestDir::new("trash-monitor-topdir");
    let home = fixture.join("data/Trash");
    let top = fixture.join("volume");
    fs::create_dir(&top).unwrap();
    let uid = crate::ipc::endpoint::uid();
    let admin = top.join(".Trash");
    let private = top.join(format!(".Trash-{uid}"));
    let target = fixture.join("target");
    item(&target.join(uid.to_string()), "shared");
    item(&target, "private");
    symlink(&target, &admin).unwrap();
    symlink(&target, &private).unwrap();

    let mut body = mount(Path::new("/"), "8:1", "/", "ext4");
    let actual = fs::read_to_string("/proc/self/mountinfo").unwrap();
    for entry in
        mount_table::entries(&actual).filter(|entry| fixture.path().starts_with(&entry.point))
    {
        body.push_str(&mount(&entry.point, entry.device, "/", entry.kind));
    }
    body.push_str(&mount(&top, "8:2", "/", "ext4"));
    body.push_str(&mount(&fixture.join("volume-alias"), "8:2", "/", "ext4"));
    assert_eq!(count(&home, &body), 0, "both symlink layouts are refused");

    fs::rename(&admin, top.join("old-admin")).unwrap();
    symlink(target.join(uid.to_string()), {
        fs::create_dir(&admin).unwrap();
        admin.join(uid.to_string())
    })
    .unwrap();
    fs::set_permissions(&admin, fs::Permissions::from_mode(0o1777)).unwrap();
    assert_eq!(
        count(&home, &body),
        0,
        "a symlinked user directory is refused"
    );

    let shared = admin.join(uid.to_string());
    fs::rename(&shared, admin.join("old-user")).unwrap();
    item(&shared, "shared");
    fs::set_permissions(&admin, fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(
        count(&home, &body),
        0,
        "a non-sticky shared directory is refused"
    );

    let actual = fd::directory(None, target.as_os_str(), true)
        .unwrap()
        .metadata()
        .unwrap();
    assert!(
        !owned(&actual, uid.wrapping_add(1)),
        "a wrong owner is refused"
    );
    let mut watched = Watches::new().unwrap();
    let mut items = Contents::default();
    fs::rename(&private, top.join("old-private")).unwrap();
    item(&private, "private");
    let foreign = top.join(format!(".Trash-{}", uid.wrapping_add(1)));
    item(&foreign, "private");
    watched
        .topdir(&top, uid.wrapping_add(1), &mut items, &|| false)
        .unwrap();
    assert!(items.items.is_empty());

    fs::set_permissions(&admin, fs::Permissions::from_mode(0o1777)).unwrap();
    item(&home, ".home");
    assert_eq!(
        count(&home, &body),
        3,
        "both valid topdir layouts and home count"
    );
}

#[test]
fn overflow_invalidates_even_without_a_watch_descriptor() {
    let watches = Watches::new().unwrap();
    assert_eq!(
        watches.event(-1, fd::IN_Q_OVERFLOW, b""),
        Change::Invalidate
    );
}

#[test]
fn home_ancestor_attrib_stays_silent_while_topdir_sticky_attrib_scans() {
    let fixture = TestDir::new("trash-monitor-attrib-mask");
    let home = fixture.join("data/Trash");
    let top = fixture.join("volume");
    let sibling = fixture.join("unrelated-sibling");
    item(&home, "kept");
    fs::create_dir(&top).unwrap();
    let admin = top.join(".Trash");
    fs::create_dir(&admin).unwrap();
    fs::set_permissions(&admin, fs::Permissions::from_mode(0o777)).unwrap();
    fs::write(&sibling, "x").unwrap();

    let mut body = host_mount_body(&fixture);
    body.push_str(&mount(&top, "8:2", "/", "ext4"));
    let scan = Watches::new()
        .unwrap()
        .scan(&home, &body, &|| false)
        .unwrap();

    fs::set_permissions(&sibling, fs::Permissions::from_mode(0o600)).unwrap();
    let mut raw = [0u8; 256];
    assert_eq!(
        fd::events(&scan.watches.fd, &mut raw).unwrap(),
        0,
        "sibling metadata touch in a home ancestor must not queue inotify events"
    );

    fs::set_permissions(&admin, fs::Permissions::from_mode(0o1777)).unwrap();
    assert_eq!(
        scan.watches.read().unwrap(),
        Change::Scan,
        "sticky-bit change on topdir .Trash must still trigger a rescan"
    );
}
