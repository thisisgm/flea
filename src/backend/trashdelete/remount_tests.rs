// Replay on a later mount: a new device number, and FUSE file numbers that change on rename.
use super::mount_view::{edit_record, remount_record, renumber_device, Fuse};
use super::*;

// A new file with the same content, mode and time: what a FUSE mount that numbers by path shows after a rename.
fn renumber(d: &TestDir, path: &Path) {
    guard(d, path);
    let copy = path.with_extension("renumbered");
    guard(d, &copy);
    std::fs::copy(path, &copy).unwrap();
    let modified = path.metadata().unwrap().modified().unwrap();
    std::fs::File::options()
        .write(true)
        .open(&copy)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_ne!(
        path.metadata().unwrap().ino(),
        copy.metadata().unwrap().ino()
    );
    move_path(d, &copy, path);
}
#[test]
fn recovery_survives_a_new_device_number_after_a_remount() {
    let d = TestDir::new("recovery-remounted");
    let (reviewed, quarantine, journal) = fixture(&d, None, None);
    let path = journal.path.clone();
    drop(journal);
    claim(&d, &reviewed, &quarantine, true);
    remount_record(d.path(), &path);
    clean(&d, &quarantine, &path);
    assert!(reviewed.path.exists() && reviewed.info.exists());
}

#[test]
fn recovery_returns_renumbered_claims_on_a_fuse_mount_only() {
    let d = TestDir::new("recovery-renumbered");
    let (reviewed, quarantine, journal) = fixture(&d, Some("child"), None);
    let path = journal.path.clone();
    drop(journal);
    claim(&d, &reviewed, &quarantine, true);
    let child = claim_node(&d, &reviewed, &quarantine, Path::new("child"));
    renumber(&d, &child);
    renumber(&d, &quarantine.join("metadata"));
    let report = replay(&d);
    assert_eq!((report.recovered, report.failures.len()), (0, 1));
    assert!(child.exists() && path.exists());
    let _fuse = Fuse::on();
    clean(&d, &quarantine, &path);
    assert_eq!(
        std::fs::read_to_string(reviewed.path.join("child")).unwrap(),
        "payload"
    );
    assert!(reviewed.info.exists());
}

#[test]
fn recovery_on_a_fuse_mount_still_refuses_an_edited_claim() {
    let d = TestDir::new("recovery-renumbered-edit");
    let (reviewed, quarantine, journal) = fixture(&d, None, None);
    let path = journal.path.clone();
    drop(journal);
    claim(&d, &reviewed, &quarantine, false);
    let claimed = quarantine.join("payload");
    guard(&d, &claimed);
    std::fs::write(&claimed, "somebody else's bytes").unwrap();
    let _fuse = Fuse::on();
    let report = replay(&d);
    assert_eq!((report.recovered, report.failures.len()), (0, 1));
    assert!(claimed.exists() && !reviewed.path.exists() && path.exists());
}

fn folder(dev: u64, ino: u64) -> Identity {
    Identity { dev, ino, size: 0, mtime: 0, nanos: 0, mode: 0o040755 }
}

#[test]
fn a_mount_that_reuses_an_old_device_number_is_never_the_saved_one() {
    let d = TestDir::new("recovery-reused-number");
    let source = d.dir("files").join("item");
    // Reviewed when the Trash was on device 41, which is device 57 now; 65 is an unrelated mount.
    let cases = [
        (41, 57, true),
        (41, 41, false),
        (41, 65, false),
        (65, 65, true),
        (65, 57, false),
        (65, 41, false),
        (57, 57, false),
    ];
    for fuse in [false, true] {
        let _fuse = fuse.then(Fuse::on);
        let view = MountView::of(&source, &folder(41, 1), &folder(57, 1));
        for (saved_dev, live_dev, same) in cases {
            for moved in [false, true] {
                for ino in [100, 200] {
                    let (saved, live) = (folder(saved_dev, 100), folder(live_dev, ino));
                    let renumbered = fuse && moved && saved_dev == 41;
                    let expected = same && (ino == 100 || renumbered);
                    let case = format!("{saved_dev} read as {live_dev}:{ino}, fuse {fuse}, moved {moved}");
                    let read = view.read(moved, &saved, live.clone());
                    assert_eq!(saved.matches_survivor(&read), expected, "{case}");
                    assert_eq!(same_node(&read, &saved), expected, "{case}");
                    if moved {
                        assert_eq!(view.is_moved(&saved, live), expected, "{case}");
                    }
                }
            }
        }
    }
}

// A restored folder whose metadata is still claimed, with the journal that names `destination`.
fn restored_folder(d: &TestDir, destination: &Path) -> (PathBuf, PathBuf) {
    let (reviewed, quarantine, journal) = fixture(d, Some("child"), Some(destination));
    let path = journal.path.clone();
    drop(journal);
    claim(d, &reviewed, &quarantine, true);
    move_path(d, &quarantine.join("payload"), &d.join("restored"));
    (quarantine, path)
}

#[test]
fn a_restore_is_not_proven_by_a_folder_on_a_mount_with_the_old_device_number() {
    let d = TestDir::new("recovery-reused-device");
    // `/dev` is always a mount of its own, and replay only reads its identity.
    let other = Path::new("/dev").metadata().unwrap();
    assert_ne!(other.dev(), d.path().metadata().unwrap().dev());
    std::fs::set_permissions(d.dir("files/item"), other.permissions()).unwrap();
    std::os::unix::fs::symlink("/", d.join("root")).unwrap();
    let (quarantine, path) = restored_folder(&d, &d.join("root/dev"));
    renumber_device(&path, d.path().metadata().unwrap().dev(), other.dev());
    let _fuse = Fuse::on();
    let report = replay(&d);
    assert!(quarantine.join("metadata").exists(), "the claimed metadata was removed");
    assert_eq!((report.recovered, report.failures.len()), (0, 1));
    assert!(path.exists());
}

#[test]
fn a_restore_is_proven_by_its_renumbered_folder_on_the_remounted_drive() {
    let d = TestDir::new("recovery-restored-remount");
    let (quarantine, path) = restored_folder(&d, &d.join("restored"));
    remount_record(d.path(), &path);
    edit_record(&path, |name, identity| {
        if name == "payload" {
            identity.ino += 1;
        }
    });
    let _fuse = Fuse::on();
    clean(&d, &quarantine, &path);
    assert!(d.join("restored/child").exists());
}

#[test]
fn a_record_is_renumbered_without_touching_its_frame_lengths() {
    // A node is 56 bytes and its name, so these two frames are 59 and 64 bytes long.
    for dev in [59, 64] {
        let d = TestDir::new("recovery-renumber-record");
        let path = d.join("record");
        let header = |dev: u64| format!(r#"{{"version":1,"parent":"{}"}}"#, folder(dev, 64).saved());
        let node = |dev: u64, name: &str| {
            let identity = Identity { size: 59, mtime: 64, ..folder(dev, 59) };
            Node { relative: name.into(), identity, children: 64 }.encode()
        };
        let frames = |dev| [header(dev).into_bytes(), node(dev, "sub"), node(dev, "sub/leaf")];
        let mut record = Manifest::create(&path).unwrap();
        for frame in frames(dev) {
            record.append(&frame).unwrap();
        }
        drop(record);
        renumber_device(&path, dev, 41);
        let record = Manifest::open_inactive(&path).unwrap().unwrap();
        let (records, mut offset) = (record.records(), 0);
        for (at, expected) in frames(41).into_iter().enumerate() {
            assert_eq!(records.next(&mut offset), Ok(Some(expected)), "device {dev}, frame {at}");
        }
        assert_eq!(records.next(&mut offset), Ok(None), "device {dev}");
    }
}
