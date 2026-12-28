// Replay on a later mount: a new device number, and FUSE file numbers that change on rename.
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
struct Fuse;
impl Fuse {
    fn on() -> Self {
        super::mount_view::SIMULATED_FUSE.set(true);
        Self
    }
}
impl Drop for Fuse {
    fn drop(&mut self) {
        super::mount_view::SIMULATED_FUSE.set(false);
    }
}
// The record as an earlier mount would have written it: every saved device number is another one.
fn remount(d: &TestDir, journal: &Path) {
    guard(d, journal);
    let dev = d.path().metadata().unwrap().dev().to_string();
    let other: String = dev
        .chars()
        .map(|digit| if digit == '1' { '2' } else { '1' })
        .collect();
    let mut bytes = std::fs::read(journal).unwrap();
    let saved = format!(":\"{dev},");
    let replaced = format!(":\"{other},");
    let mut found = 0;
    for at in 0..bytes.len().saturating_sub(saved.len()) {
        if bytes[at..].starts_with(saved.as_bytes()) {
            bytes[at..at + saved.len()].copy_from_slice(replaced.as_bytes());
            found += 1;
        }
    }
    assert!(found > 0, "no saved device number in the record");
    std::fs::write(journal, bytes).unwrap();
}

#[test]
fn recovery_survives_a_new_device_number_after_a_remount() {
    let d = TestDir::new("recovery-remounted");
    let (reviewed, quarantine, journal) = fixture(&d, None, None);
    let path = journal.path.clone();
    drop(journal);
    claim(&d, &reviewed, &quarantine, true);
    remount(&d, &path);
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
