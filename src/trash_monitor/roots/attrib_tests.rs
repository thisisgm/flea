use super::*;
use crate::backend::testdir::TestDir;
use crate::mount_table;
use std::os::unix::fs::PermissionsExt;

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

fn item(root: &Path, name: &str) {
    fs::create_dir_all(root.join("files")).unwrap();
    fs::write(root.join("files").join(name), "").unwrap();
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

#[test]
fn unreadable_topdir_files_rescans_when_permissions_are_restored() {
    let fixture = TestDir::new("trash-monitor-files-chmod");
    let home = fixture.join("data/Trash");
    let top = fixture.join("volume");
    let uid = crate::ipc::endpoint::uid();
    let private = top.join(format!(".Trash-{uid}"));
    let files = private.join("files");
    item(&home, "home-item");
    item(&private, "volume-item");
    fs::set_permissions(&files, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&files).is_ok() {
        fs::set_permissions(&files, fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }

    let mut body = host_mount_body(&fixture);
    body.push_str(&mount(&top, "8:2", "/", "ext4"));
    let scan = Watches::new()
        .unwrap()
        .scan(&home, &body, &|| false)
        .unwrap();
    assert_eq!(
        scan.count(),
        1,
        "unreadable volume files directory is skipped"
    );

    fs::set_permissions(&files, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        scan.watches.read().unwrap(),
        Change::Scan,
        "restoring permissions on .Trash-<uid>/files must trigger a rescan"
    );

    let after = Watches::new()
        .unwrap()
        .scan(&home, &body, &|| false)
        .unwrap();
    assert_eq!(
        after.count(),
        2,
        "rescan includes restored volume trash item"
    );
}
