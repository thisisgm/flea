// After a failed Undo on sshfs an older step may still use a name that has its own file again, and no other name of the rename.
use super::*;
use std::os::unix::fs::MetadataExt;

fn unsure_after(dir: &TestDir, entry: &Entry, at: usize, act: impl FnOnce()) -> Unsure {
    let device = crate::backend::mountinfo::dev_majmin(dir.path().metadata().unwrap().dev());
    let mounts = format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {device} / {} rw - fuse.sshfs me@nas:/ rw\n", dir.path().display());
    let (mut count, mut act, mut unsure) = (0, Some(act), Unsure::default());
    let count_moves = &mut |_, _| {
        count += 1;
        if count == at {
            act.take().unwrap()();
        }
    };
    run(entry, &mounts, count_moves, &mut unsure).unwrap_err();
    assert!(unsure.redo);
    unsure
}

fn named(dir: &TestDir, unsure: &Unsure) -> Vec<&'static str> {
    ["a", "b", "c", "d"].into_iter().filter(|name| unsure.names.contains(&dir.path().join(name))).collect()
}

#[test]
fn a_name_that_has_its_own_file_again_is_sure() {
    let dir = TestDir::new("undo-staged-sure");
    let entry = renamed(&dir, &["b", "a", "d", "c"]);
    let lost = staged(&entry)[3].clone();
    let unsure = unsure_after(&dir, &entry, 4, || std::fs::rename(&lost, dir.path().join("lost")).unwrap());
    assert_eq!(["a", "b", "c"].map(|name| text(&dir.path().join(name))), ["a", "b", "c"]);
    assert_eq!(named(&dir, &unsure), ["d"]);
}

// The way back found the newer name taken and used the old one.
#[test]
fn a_name_that_the_way_back_gave_to_its_own_file_is_sure() {
    let dir = TestDir::new("undo-staged-sure-back");
    let entry = renamed(&dir, &["b", "a"]);
    let [a, b] = ["a", "b"].map(|name| dir.path().join(name));
    let (new, away) = (a.clone(), dir.path().join("away"));
    let unsure = unsure_after(&dir, &entry, 1, || {
        std::fs::rename(&b, &away).unwrap();
        test_force_fallback(true);
        test_fail_hard_link(Some(libc::EOPNOTSUPP));
        test_before_fallback_link(Some(Box::new(move || std::fs::write(new, "theirs").unwrap())));
    });
    test_force_fallback(false);
    test_fail_hard_link(None);
    test_before_fallback_link(None);
    assert_eq!(text(&b), "b");
    assert_eq!(named(&dir, &unsure), ["a"]);
}
