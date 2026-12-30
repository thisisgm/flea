use super::{AFTER_FIRST, case_twin_move_with_retry};
use crate::backend::renamecompat::{test_before_copy, test_fail_renameat2};
use crate::backend::testdir::TestDir;
use crate::backend::undo::ItemIdentity;
use std::fs;

#[test]
fn a_plain_first_hop_cannot_authorize_copying_and_deleting_a_replacement() {
    let d = TestDir::new("mixed-twin");
    let source = d.file("item", "ours");
    let target = d.join("ITEM");
    let aside = d.join("aside");
    let expected = ItemIdentity::inspect(&source).unwrap();
    AFTER_FIRST.with(|slot| slot.set(Some(Box::new(move |at| {
        test_fail_renameat2(libc::EXDEV);
        let at = at.to_path_buf();
        test_before_copy(move || {
            fs::rename(&at, &aside).unwrap();
            fs::write(&at, "theirs").unwrap();
        });
    }))));
    let mut retry_safe = true;
    let result = case_twin_move_with_retry(&source, &target, Some(&expected), &mut retry_safe);
    assert!(result.is_err(), "{result:?}");
    assert!(!retry_safe && !target.exists());
    let temp = fs::read_dir(d.path()).unwrap().map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap().as_encoded_bytes().starts_with(b".flea-case-"));
    assert_eq!(temp.and_then(|at| fs::read_to_string(at).ok()).as_deref(), Some("theirs"));
}
