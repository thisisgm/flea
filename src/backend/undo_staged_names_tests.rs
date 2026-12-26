// Names that look like ours and are not: hard links, names a person gave, and names with another drive on them.
use super::*;
use std::collections::BTreeMap;
use std::ffi::OsString;

// Every entry of the folder with the number of the file it is.
fn listing(dir: &TestDir) -> BTreeMap<OsString, u64> {
    let number = |entry: std::fs::DirEntry| (entry.file_name(), std::os::unix::fs::DirEntryExt::ino(&entry));
    std::fs::read_dir(dir.path()).unwrap().map(|entry| number(entry.unwrap())).collect()
}

// A name this Undo needs is a second name of one of the renamed files.
#[test]
fn a_hard_link_at_a_needed_name_stops_the_undo_before_anything_moves() {
    for (names, source, first_hidden) in [(["b", "c"], "b", false), (["b", "c"], "c", false), (["b", "a"], "a", true), (["b", "a"], "b", true)] {
        let dir = TestDir::new("undo-staged-link");
        let entry = renamed(&dir, &names);
        let link = if first_hidden { staged(&entry)[0].clone() } else { dir.path().join("a") };
        std::fs::hard_link(dir.path().join(source), &link).unwrap();
        let before = listing(&dir);
        let (moves, result) = undo(&entry);
        let error = result.unwrap_err();
        assert_eq!((moves, error.msg.as_str(), error.path.as_str()), (0, "already exists", link.to_str().unwrap()));
        assert_eq!(listing(&dir), before, "{names:?} {source}");
    }
}

#[test]
fn a_name_that_a_person_gave_is_not_a_hidden_one() {
    let ours = |name: &str| temporary(&Path::new("/d").join(name));
    assert!(ours(".flea-bulk-4711-0-1"));
    for name in [".flea-bulk-notes", ".flea-bulk-", ".flea-bulk-1-2", ".flea-bulk-1--2", ".flea-bulk-1-2-3-4", ".flea-bulk-1-2-x", "4711-0-1"] {
        assert!(!ours(name), "{name}");
    }
    // A swap that also gave such a name is looked at first, like every other.
    let dir = TestDir::new("undo-staged-notes");
    let entry = renamed(&dir, &["b", "a", ".flea-bulk-notes"]);
    std::fs::rename(dir.path().join("b"), dir.path().join("away")).unwrap();
    let before = listing(&dir);
    assert!(undo(&entry).1.is_err());
    assert_eq!(listing(&dir), before);
    // A plain rename to such a name, and then somebody else's file under it: nothing of ours is hidden there.
    let dir = TestDir::new("undo-staged-keep");
    let entry = renamed(&dir, &[".flea-bulk-keep"]);
    let [keep, away] = [".flea-bulk-keep", "away"].map(|name| dir.path().join(name));
    std::fs::rename(&keep, &away).unwrap();
    std::fs::write(&keep, "theirs").unwrap();
    let error = undo(&entry).1.unwrap_err();
    assert!(!error.msg.contains("hidden"), "{}", error.msg);
    assert_eq!((text(&keep), text(&away)), ("theirs".into(), "a".into()));
}

// A server mounted right on one of the names is asked with a time limit, also when the folder is a local disk.
#[test]
fn a_silent_drive_on_one_name_does_not_hold_the_undo() {
    for index in 0..4 {
        let dir = TestDir::new("undo-staged-mount");
        let entry = renamed(&dir, &["b", "c"]);
        let hidden = staged(&entry).remove(0);
        let place = [dir.path().join("b"), dir.path().join("c"), dir.path().join("a"), hidden][index].clone();
        let mounts = format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 0:9 / {} rw - fuse.sshfs nas:/ rw\n", place.display());
        let _silent = iomount::test_hold_stuck(place.clone());
        let before = listing(&dir);
        let out = super::super::super::run_undo_pass(&mut crate::backend::undo::Journal::new(), &entry, &mounts, false);
        let error = out.result.unwrap_err();
        assert_eq!(error.msg, format!("{} is not responding.", place.display()));
        assert_eq!(listing(&dir), before);
    }
}
