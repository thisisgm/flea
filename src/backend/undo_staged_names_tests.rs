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
    let at = |name: &str| numbers(&Path::new("/d").join(name));
    assert_eq!(at(".flea-bulk-4711-3-1"), Some((4711, 3)));
    for name in [".flea-bulk-notes", ".flea-bulk-", ".flea-bulk-1-2", ".flea-bulk-1--2", ".flea-bulk-1-2-3-4", ".flea-bulk-1-2-x", "4711-0-1"] {
        assert_eq!(at(name), None, "{name}");
    }
    // A swap that also gave such a name is looked at first, like every other, even when the name has the form of ours.
    for (names, gone) in [(["b", "a", ".flea-bulk-notes"], "b"), (["b", "a", ".flea-bulk-4567-0-1"], "b"), ([".flea-bulk-4567-2-1", "c", "b"], "c")] {
        let dir = TestDir::new("undo-staged-notes");
        let entry = renamed(&dir, &names);
        std::fs::rename(dir.path().join(gone), dir.path().join("away")).unwrap();
        let before = listing(&dir);
        assert!(undo(&entry).1.is_err());
        assert_eq!(listing(&dir), before, "{names:?}");
    }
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

// A rename that stopped halfway, and then somebody put another file under the hidden name. Ours is not there, so the message does not send anyone to it.
#[test]
fn a_file_of_somebody_else_under_a_hidden_name_is_not_named() {
    let dir = TestDir::new("undo-staged-foreign");
    let mut entry = renamed(&dir, &["b", "a"]);
    undo(&entry).1.unwrap();
    let places = staged(&entry);
    entry.steps.truncate(2);
    for (step, name) in entry.steps.iter_mut().zip(["a", "b"]) {
        let Step::Moved { from, to, after, .. } = step else { panic!("only moves") };
        assert_eq!(*from, dir.path().join(name));
        std::fs::rename(&*from, &*to).unwrap();
        *after = seen_at(to);
    }
    std::fs::rename(&places[1], dir.path().join("saved")).unwrap();
    std::fs::write(&places[1], "theirs").unwrap();
    let error = undo(&entry).1.unwrap_err();
    assert_eq!(error.msg, format!("{REPLACED}\nfiles may remain under hidden names:\n{}", places[0].display()));
    assert_eq!((text(&places[0]), text(&places[1])), ("a".into(), "theirs".into()));
}

// The window and the terminal both show a new row for each line break in the message, so a folder's name must not add one.
#[test]
fn a_line_break_in_a_folder_name_adds_no_row_to_the_message() {
    let dir = TestDir::new("undo-staged-breaks");
    let seen = seen_at(&dir.file("a", "a"));
    let folder = Path::new("/d\nundo: done\r\u{2028}\u{2029}\u{85}e");
    let step = |name: &str, hidden: &str| Step::Moved { from: folder.join(name), to: folder.join(hidden), before: seen.clone(), after: seen.clone(), rename_fat: false };
    let steps = [step("a", ".flea-bulk-7-0-1"), step("b", ".flea-bulk-7-1-1")];
    let shown = r"/d\nundo: done\r\u{2028}\u{2029}\u{85}e/.flea-bulk-";
    for (count, end) in [(1, "7-0-1"), (2, "* (2 items)")] {
        let entry = Entry { op: "bulkrename".into(), steps: steps[..count].to_vec() };
        let error = name_hidden(&entry, 0, refused(folder, "gone"));
        assert_eq!(error.msg, format!("gone\nfiles may remain under hidden names:\n{shown}{end}"));
    }
}

#[test]
fn a_replaced_staged_file_in_a_raw_folder_is_not_reported_as_ours() {
    use std::os::unix::ffi::OsStrExt;

    let dir = TestDir::new("undo-staged-raw");
    let folder = dir.path().join(std::ffi::OsStr::from_bytes(b"raw-\xff"));
    std::fs::create_dir(&folder).unwrap();
    let staged = folder.join(".flea-bulk-7-0-1");
    std::fs::write(&staged, "theirs").unwrap();
    let seen = seen_at(&dir.file("saved", "ours"));
    let moved = |from, to| Step::Moved {
        from, to, before: seen.clone(), after: seen.clone(), rename_fat: false,
    };
    let entry = Entry {
        op: "bulkrename".into(),
        steps: vec![moved(folder.join("a"), staged.clone()), moved(staged.clone(), folder.join("b"))],
    };
    let mut freed = super::super::super::Freed::default();
    let mut batch = super::super::super::UndoBatch::new();
    let refusal = super::super::super::reverse_one(
        &entry.steps[0], &entry.op, "", &mut freed, &mut batch, &mut |_, _| {},
    ).unwrap_err();
    let error = name_hidden(&entry, 1, refusal);
    assert_eq!(error.path, path_text(&staged));
    assert_eq!(error.msg, "the moved item was replaced and its replacement is under a temporary name");
    assert_eq!(text(&staged), "theirs");
}
