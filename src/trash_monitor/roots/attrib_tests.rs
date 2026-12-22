use super::tests::{host_mount_body, item, mount};
use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

// One read holds 8 KiB, which other tests' /tmp entries can fill ahead of the change under test.
fn queued_change(watches: &Watches) -> Change {
    let mut change = Change::None;
    while change == Change::None {
        let mut seen = Change::None;
        let size = watches
            .drain(|wd, mask, name| seen = seen.max(watches.event(wd, mask, name)))
            .unwrap();
        if size == 0 {
            break;
        }
        change = seen;
    }
    change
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
    // The marker queues behind anything the touch queued, and names the fixture's own watch.
    fs::write(fixture.join("marker"), "x").unwrap();
    let mut events = Vec::new();
    let fixture_wd = loop {
        let size = scan
            .watches
            .drain(|wd, mask, name| events.push((wd, mask, name.to_vec())))
            .unwrap();
        assert_ne!(size, 0, "the home ancestor watch must report the marker");
        if let Some((wd, ..)) = events.iter().find(|(.., name)| name == b"marker") {
            break *wd;
        }
    };
    // Directories above the fixture, /tmp among them, may only add other tests' entry events.
    events.retain(|(wd, mask, _)| *wd == fixture_wd || mask & ENTRY == 0);
    assert_eq!(
        events,
        [(fixture_wd, fd::IN_CREATE, b"marker".to_vec())],
        "sibling metadata touch in a home ancestor must not queue inotify events"
    );

    fs::set_permissions(&admin, fs::Permissions::from_mode(0o1777)).unwrap();
    assert_eq!(
        queued_change(&scan.watches),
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
        queued_change(&scan.watches),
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

#[test]
fn unreadable_shared_uid_dir_rescans_when_permissions_are_restored() {
    let fixture = TestDir::new("trash-monitor-shared-uid-chmod");
    let home = fixture.join("data/Trash");
    let top = fixture.join("volume");
    let uid = crate::ipc::endpoint::uid();
    let admin = top.join(".Trash");
    let shared_uid = admin.join(uid.to_string());
    item(&home, "home-item");
    item(&shared_uid, "shared-item");
    fs::set_permissions(&admin, fs::Permissions::from_mode(0o1777)).unwrap();
    fs::set_permissions(&shared_uid, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&shared_uid).is_ok() {
        fs::set_permissions(&shared_uid, fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }

    let mut body = host_mount_body(&fixture);
    body.push_str(&mount(&top, "8:2", "/", "ext4"));
    let scan = Watches::new()
        .unwrap()
        .scan(&home, &body, &|| false)
        .unwrap();
    assert_eq!(scan.count(), 1, "unreadable .Trash/<uid> is skipped");

    fs::set_permissions(&shared_uid, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        queued_change(&scan.watches),
        Change::Scan,
        "restoring permissions on .Trash/<uid> must trigger a rescan"
    );

    let after = Watches::new()
        .unwrap()
        .scan(&home, &body, &|| false)
        .unwrap();
    assert_eq!(after.count(), 2, "rescan includes restored shared item");
}
