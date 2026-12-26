use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn r4_competing_plain_payload_survives() {
    let d = TestDir::new("trash-random-name");
    let top = d.dir("mnt");
    let original = d.file("mnt/item", "original");
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    let competing = loc.root.join("files/item");
    let target = competing.clone();
    test_before_rename(Some(Box::new(move || {
        std::fs::write(target, "competing payload").unwrap();
    })));
    let result = move_one(
        &loc,
        &original,
        &Mutex::default(),
        &AtomicBool::default(),
        &AtomicBool::default(),
    );
    assert!(matches!(result, ItemOutcome::Moved(_)));
    assert_eq!(
        std::fs::read_to_string(competing).unwrap(),
        "competing payload"
    );
    assert_eq!(
        std::fs::read_dir(loc.root.join("files")).unwrap().count(),
        2
    );
}

#[test]
fn r4_replayed_rename_keeps_the_record_for_the_landed_item() {
    let d = TestDir::new("trash-rename-replay");
    let top = d.dir("mnt");
    let original = d.file("mnt/item", "");
    let loc = locations::at(&top, true).into_iter().next().unwrap();
    REPLAY_RENAME.with(|slot| slot.set(true));
    let result = move_one(
        &loc,
        &original,
        &Mutex::default(),
        &AtomicBool::default(),
        &AtomicBool::default(),
    );
    let landed = std::fs::read_dir(loc.root.join("files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert!(loc
        .root
        .join("info")
        .join(super::super::info_name(&landed.file_name()))
        .is_file());
    assert!(matches!(result, ItemOutcome::Moved(_)));
    assert!(!original.exists());
    assert_eq!(std::fs::read(landed.path()).unwrap(), b"");
}
