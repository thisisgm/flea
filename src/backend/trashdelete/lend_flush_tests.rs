// A marker goes only after its folder's own mode is on the disk; a sync that fails keeps the marker for recovery.
use super::bits::folder;
use super::recovery::*;
use super::*;

thread_local! {
    static SYNCS: Cell<usize> = const { Cell::new(0) };
    static FAILS: Cell<bool> = const { Cell::new(false) };
}
const EIO: i32 = 5;

// Every sync of a folder whose mode was put back passes here first.
pub(in crate::backend::trashdelete::lend) fn restored() -> std::io::Result<()> {
    SYNCS.with(|count| count.set(count.get() + 1));
    if FAILS.with(Cell::get) {
        return Err(std::io::Error::from_raw_os_error(EIO));
    }
    Ok(())
}
fn while_syncs_fail<T>(work: impl FnOnce() -> T) -> T {
    FAILS.with(|value| value.set(true));
    let done = work();
    FAILS.with(|value| value.set(false));
    done
}
fn syncs_in(work: impl FnOnce()) -> usize {
    let before = SYNCS.with(Cell::get);
    work();
    SYNCS.with(Cell::get) - before
}

#[test]
fn a_folder_given_back_is_synced_before_its_marker_goes() {
    let d = TestDir::new("lend-flush");
    let (path, quarantine) = (d.dir("folder"), d.dir("quarantine"));
    set(&path, READ_ONLY);
    let mut lent = folder(&path, &quarantine).unwrap();
    assert!(lent.lend());
    assert_eq!(syncs_in(|| lent.give_back()), 1);
    assert_eq!(mode(&path), READ_ONLY);
    assert!(empty(&quarantine), "a synced folder keeps no marker");
    assert_eq!(syncs_in(|| drop(lent)), 0, "it is given back once");
}

#[test]
fn a_folder_given_back_without_its_sync_keeps_its_marker() {
    let d = TestDir::new("lend-flush-fails");
    let (path, quarantine) = (d.dir("folder"), d.dir("quarantine"));
    set(&path, READ_ONLY);
    let mut lent = folder(&path, &quarantine).unwrap();
    assert!(lent.lend());
    let marker = lent.marker.clone().unwrap();
    while_syncs_fail(|| lent.give_back());
    assert_eq!(mode(&path), READ_ONLY, "the mode is back before its sync");
    assert!(quarantine.join(&marker).is_file());
    // Linux reports a failed write to one sync only, so a later clean one proves nothing here.
    drop(lent);
    assert!(quarantine.join(&marker).is_file());
}

#[test]
fn a_recovery_whose_sync_fails_keeps_the_marker_and_the_next_syncs_again() {
    let d = TestDir::new("lend-flush-recovery");
    let (root, marker) = lent_at_source(&d);
    for case in ["lent", "mode already back"] {
        let report = while_syncs_fail(|| recover(&d.join("recovery"))).unwrap();
        assert_eq!((report.recovered, report.failures.len()), (0, 1), "{case}");
        assert_eq!(mode(&root), READ_ONLY, "{case}");
        assert!(marker.is_file(), "{case}");
    }
    assert_eq!(syncs_in(|| assert_recovered(&d)), 1);
    assert_eq!(mode(&root), READ_ONLY);
    assert!(!marker.exists());
    assert_deleted(&d);
}

#[test]
fn a_delete_whose_syncs_fail_is_recovered_with_every_reviewed_mode() {
    let d = TestDir::new("lend-flush-delete");
    let root = locked_item(&d);
    let reviewed = prepare(&d).unwrap();
    while_syncs_fail(|| reviewed.delete(&d.join("recovery"))).unwrap_err();
    let kept = std::fs::read_dir(quarantine(&d)).unwrap().flatten();
    let marked = |name: OsString| name.to_str().unwrap().starts_with("lent-");
    assert!(kept.map(|entry| entry.file_name()).any(marked));
    assert_recovered(&d);
    assert_reviewed_modes(&root, 0);
    assert!(root.is_dir() && d.join("info/item.trashinfo").is_file());
    assert_deleted(&d);
}
