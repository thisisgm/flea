use super::*;

const MODE: u32 = 0o755;

fn reviewed_folder(d: &TestDir) -> Reviewed {
    let (item, _) = fixture(d, "item", "nested");
    std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(MODE)).unwrap();
    let id = identity(&item.path).unwrap();
    let mut item = Reviewed::inspect(item.path, &format!("l{}:{}", id.dev, id.ino)).unwrap();
    snapshot(d, &mut item);
    item
}

fn interrupt_after(item: &Reviewed, root: &Path, nodes: usize) {
    let mut removed = 0;
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        item.delete_cancellable(root, &Cancellation::default(), || {
            removed += 1;
            assert!(removed < nodes, "interrupted after {nodes} deletions");
        })
    }));
    assert!(interrupted.is_err());
    assert_eq!(removed, nodes);
}

fn only_entry(folder: &Path, skip: &Path) -> PathBuf {
    let mut entries = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path != skip);
    let found = entries.next().unwrap();
    assert!(entries.next().is_none());
    found
}

fn assert_known_local(path: &Path) {
    let magic = crate::backend::fsinfo::magic_of(path);
    assert!(magic.is_some() && magic != Some(crate::backend::copyread::FUSE_MAGIC));
}

// The filesystem probe fails while deleting and answers as a local mount again before replay.
fn replay_after_a_failed_probe(replaced: bool) {
    let d = TestDir::new("trash-replay-in-place");
    let root = d.join("recovery");
    let (item, info) = {
        let _fail_statfs = crate::backend::fsinfo::FailStatfs::on();
        let item = reviewed_folder(&d);
        let info = std::fs::read(&item.info).unwrap();
        interrupt_after(&item, &root, 1);
        (item, info)
    };
    assert_known_local(&d.join("files"));
    assert!(item.path.join("sub").is_dir() && !item.path.join("sub/a.txt").exists());
    let quarantine = only_entry(&d.join("files"), &item.path);
    assert!(!quarantine.join("payload").exists() && !item.info.exists());
    let journal = only_entry(&root, Path::new(""));
    let journal_bytes = std::fs::read(&journal).unwrap();
    if replaced {
        std::fs::rename(&item.path, d.join("saved")).unwrap();
        d.dir("files/item/other");
        std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(MODE)).unwrap();
        let live = identity(&item.path).unwrap();
        assert_eq!((live.dev, live.mode), (item.payload.dev, item.payload.mode));
        assert_ne!(live.ino, item.payload.ino);
    }
    let report = recover(&root).unwrap();
    if replaced {
        assert_eq!((report.recovered, report.failures.len()), (0, 1));
        assert_eq!(std::fs::read(quarantine.join("metadata")).unwrap(), info);
        assert_eq!(std::fs::read(&journal).unwrap(), journal_bytes);
        assert!(item.path.join("other").is_dir() && !item.info.exists());
        let header = String::from_utf8_lossy(&journal_bytes);
        assert!(header.contains(r#"{"version":1,"#) && header.contains(r#","inPlace":true}"#));
    } else {
        assert_eq!((report.recovered, report.failures), (1, Vec::new()));
        assert_eq!(std::fs::read(&item.info).unwrap(), info);
        assert!(item.path.join("sub").is_dir() && !quarantine.exists() && !journal.exists());
    }
}

#[test]
fn replay_keeps_metadata_when_the_probe_failed_only_while_deleting_in_place() {
    replay_after_a_failed_probe(true);
}

#[test]
fn replay_returns_metadata_to_the_exact_folder_after_a_failed_probe() {
    replay_after_a_failed_probe(false);
}

#[derive(Clone, Copy, PartialEq)]
enum Probe {
    Local,
    Fuse,
    Failed,
}

// A staged delete writes no `inPlace` field, so its record is also what an older build left.
fn replay_without_the_field(mode: u32, probe: Probe) {
    let d = TestDir::new("trash-replay-staged");
    let root = d.join("recovery");
    let item = reviewed_folder(&d);
    assert_known_local(&d.join("files"));
    // Made before the delete, so it cannot reuse the deleted folder's file number.
    let later = d.dir("later");
    std::fs::set_permissions(&later, std::fs::Permissions::from_mode(mode)).unwrap();
    interrupt_after(&item, &root, 3);
    std::fs::rename(&later, &item.path).unwrap();
    let arrived = identity(&item.path).unwrap();
    let quarantine = only_entry(&d.join("files"), &item.path);
    assert!(quarantine.join("metadata").exists() && !quarantine.join("payload").exists());
    let journal = only_entry(&root, Path::new(""));
    let header = String::from_utf8_lossy(&std::fs::read(&journal).unwrap()).into_owned();
    assert!(header.contains(r#"{"version":1,"#) && !header.contains("inPlace"));
    let _fuse = (probe == Probe::Fuse).then(recovery::mount_view::Fuse::on);
    let _fail_statfs = (probe == Probe::Failed).then(crate::backend::fsinfo::FailStatfs::on);
    let report = recover(&root).unwrap();
    let finished = probe == Probe::Local;
    let expected = if finished { (1, 0) } else { (0, 1) };
    assert_eq!((report.recovered, report.failures.len()), expected);
    assert_eq!(quarantine.join("metadata").exists(), !finished);
    assert_eq!(journal.exists(), !finished);
    assert!(!item.info.exists());
    assert_eq!(identity(&item.path).unwrap(), arrived);
}

#[test]
fn replay_finishes_a_staged_delete_beside_a_later_folder_of_the_same_mode() {
    replay_without_the_field(MODE, Probe::Local);
}

#[test]
fn replay_finishes_a_staged_delete_beside_a_later_folder_of_another_mode() {
    replay_without_the_field(0o700, Probe::Local);
}

#[test]
fn replay_refuses_a_record_without_the_field_where_the_mount_is_not_known_local() {
    for probe in [Probe::Fuse, Probe::Failed] {
        replay_without_the_field(MODE, probe);
    }
}
