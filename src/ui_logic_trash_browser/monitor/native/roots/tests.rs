use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};

fn mount(point: &Path, device: &str, root: &str, kind: &str) -> String {
    format!(
        "2 1 {device} {root} {} rw - {kind} /dev/test rw\n",
        point.display()
    )
}

#[test]
fn topdirs_deduplicate_devices_and_skip_remote_or_pseudo_mounts_before_opening() {
    let mut body = mount(Path::new("/"), "8:1", "/", "ext4");
    for (index, kind) in [
        "nfs",
        "cifs",
        "smb3",
        "fuse.sshfs",
        "fuse.gvfsd-fuse",
        "fuseblk",
        "proc",
        "autofs",
        "cgroup2",
        "tmpfs",
        "overlay",
    ]
    .into_iter()
    .enumerate()
    {
        let point = format!("/mnt/{kind}");
        body.push_str(&mount(Path::new(&point), &format!("0:{index}"), "/", kind));
        body.push_str(&mount(
            Path::new(&point).join("nested").as_path(),
            &format!("9:{index}"),
            "/",
            "ext4",
        ));
    }
    body.push_str(&mount(Path::new("/mnt/disk"), "8:2", "/", "ext4"));
    body.push_str(&mount(Path::new("/mnt/whole-alias"), "8:2", "/", "ext4"));
    body.push_str(&mount(
        Path::new("/mnt/bind-only"),
        "8:3",
        "/some/subdir",
        "ext4",
    ));
    body.push_str(&mount(Path::new("/mnt/btrfs"), "8:4", "/@data", "btrfs"));
    let mounts = Mounts::new(&body);
    let topdirs = mounts.topdirs(Path::new("/home/test/Trash"));
    assert!(topdirs.contains(&Path::new("/mnt/disk")));
    assert!(topdirs.contains(&Path::new("/mnt/btrfs")));
    assert!(!topdirs.contains(&Path::new("/mnt/bind-only")));
    assert!(!topdirs.contains(&Path::new("/mnt/whole-alias")));
    assert!(!topdirs.contains(&Path::new("/")));
    for kind in [
        "nfs",
        "cifs",
        "smb3",
        "fuse.sshfs",
        "fuse.gvfsd-fuse",
        "fuseblk",
        "autofs",
    ] {
        assert!(!mounts.safe(&Path::new("/mnt").join(kind).join("nested")));
        assert!(!topdirs.contains(&Path::new("/mnt").join(kind).as_path()));
    }
}

fn item(root: &Path, name: &str) {
    fs::create_dir_all(root.join("files")).unwrap();
    fs::write(root.join("files").join(name), "").unwrap();
}

fn count(home: &Path, body: &str) -> u64 {
    Watches::new().unwrap().scan(home, body).unwrap().count()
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
        .topdir(&top, uid.wrapping_add(1), &mut items)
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
