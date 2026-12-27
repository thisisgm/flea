// Which entries are looked at first, by drive and by what a later move wrote into them.
use super::*;

// The mount table as if the test folder were a drive of this kind.
pub(super) fn mounted(dir: &TestDir, fstype: &str) -> String {
    let device = crate::backend::mountinfo::dev_majmin(std::os::unix::fs::MetadataExt::dev(&dir.path().metadata().unwrap()));
    format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {device} / {} rw - {fstype} nas:/ rw\n", dir.path().display())
}

// XFS of the old format and many NTFS drivers know no birth time.
fn unborn(id: &ItemIdentity) -> ItemIdentity {
    let (dev, ino, kind, len, mtime, ctime, _) = id.to_parts();
    ItemIdentity::from_parts(dev, ino, kind, len, mtime, ctime, None)
}

// Every record but the last of each item is made older: before Linux 6.13 a whole test can fit in one tick of the file clock.
fn aged(mut entry: Entry) -> Entry {
    let older = |id: &mut ItemIdentity| {
        let (dev, ino, kind, len, mtime, ctime, born) = id.to_parts();
        *id = ItemIdentity::from_parts(dev, ino, kind, len, mtime, (ctime.0 - 1, ctime.1), born);
    };
    for step in &mut entry.steps {
        let Step::Moved { to, before, after, .. } = step else { panic!("only moves") };
        older(before);
        if numbers(to).is_some() {
            older(after);
        }
    }
    entry
}

#[test]
fn an_interrupted_rename_keeps_the_step_by_step_undo() {
    let dir = TestDir::new("undo-staged-partial");
    let mut entry = aged(renamed(&dir, &["b", "a", "d", "c"]));
    assert!(handles(&entry, ""));
    for (fstype, ours) in [("nfs4", true), ("fuseblk", true), ("fuse.sshfs", false), ("fuse.mergerfs", false), ("fuse.rclone", false)] {
        assert_eq!(handles(&entry, &mounted(&dir, fstype)), ours, "{fstype}");
    }
    // One file was moved to a FUSE drive since, which changes only what the entry holds of it after the rename.
    let [now, proc] = [dir.path().join("a"), "/proc".into()].map(|path| seen_at(&path));
    entry.rebase(&now, &proc);
    assert!(handles(&entry, &format!("1 0 {} / / rw - fuse.sshfs nas:/ rw\n", crate::backend::mountinfo::dev_majmin(proc.parts().0))));
    entry.steps.truncate(4);
    assert!(!handles(&entry, ""), "four files are still under temporary names");
    assert!(!handles(&renamed(&TestDir::new("undo-staged-plain"), &["x", "y"]), ""), "no temporary names");
}

// A share of a mergerfs folder says nfs4, but its numbers come from the path too.
#[test]
fn a_new_number_with_the_new_name_keeps_the_step_by_step_undo() {
    let dir = TestDir::new("undo-staged-numbers");
    // One item that went through a hidden name, and one that did not.
    for name in ["b", "c"] {
        let mut entry = renamed(&dir, &["b", "a", "x"]);
        let step = entry.steps.iter_mut().find(|step| matches!(step, Step::Moved { from, .. } if from.ends_with(name)));
        let Some(Step::Moved { after, .. }) = step else { panic!("only moves") };
        let (dev, ino, kind, len, mtime, ctime, born) = after.to_parts();
        *after = ItemIdentity::from_parts(dev, ino + 1, kind, len, mtime, ctime, born);
        for (fstype, ours) in [("nfs", false), ("nfs4", false), ("cifs", false), ("virtiofs", false), ("fuseblk", true), ("xfs", true)] {
            assert_eq!(handles(&entry, &mounted(&dir, fstype)), ours, "{name} {fstype}");
        }
        // With another birth time too it is a new file: this one was moved to another disk and back since.
        let step = entry.steps.iter_mut().find(|step| matches!(step, Step::Moved { from, .. } if from.ends_with(name)));
        let Some(Step::Moved { after, .. }) = step else { panic!("only moves") };
        let (dev, ino, kind, len, mtime, ctime, born) = after.to_parts();
        if let Some((secs, nanos)) = born {
            *after = ItemIdentity::from_parts(dev, ino, kind, len, mtime, ctime, Some((secs + 1, nanos)));
            assert!(handles(&entry, &mounted(&dir, "nfs4")), "{name}");
        }
        std::fs::remove_file(dir.path().join("x")).unwrap();
    }
}

// The Undo of a move to another drive brings a file back as a new one and writes its number into the older steps that had it last.
#[test]
fn a_file_that_was_on_another_drive_since_leaves_nothing_hidden() {
    for (gone, born) in [(false, true), (true, true), (false, false), (true, false)] {
        let dir = TestDir::new("undo-staged-returned");
        let mut entry = aged(renamed(&dir, &["b", "a"]));
        let seen = |id: ItemIdentity| if born { id } else { unborn(&id) };
        for step in &mut entry.steps {
            let Step::Moved { before, after, .. } = step else { panic!("only moves") };
            (*before, *after) = (seen(before.clone()), seen(after.clone()));
        }
        let [a, b, new] = ["a", "b", "new"].map(|name| dir.path().join(name));
        let was = seen(seen_at(&a));
        std::fs::copy(&a, &new).unwrap();
        std::fs::rename(&new, &a).unwrap();
        entry.rebase(&was, &seen(seen_at(&a)));
        assert!(handles(&entry, &mounted(&dir, "nfs4")) && handles(&entry, &mounted(&dir, "xfs")));
        assert!(!gone || std::fs::rename(&b, dir.path().join("away")).is_ok());
        let (moves, result) = undo(&entry);
        assert!(result.is_err());
        assert_eq!((moves, hidden(&dir)), (0, 0), "{gone} {born}");
        assert_eq!(texts(&dir, ["a", "b", "away"]), if gone { ["b", "", "a"] } else { ["b", "a", ""] });
    }
}

// Where nothing is looked at first, a missing file leaves others hidden, as before, but never without saying where.
#[test]
fn a_failed_step_by_step_undo_names_what_it_left_hidden() {
    let dir = TestDir::new("undo-staged-named");
    let mut entry = renamed(&dir, &["b", "a"]);
    std::fs::rename(dir.path().join("b"), dir.path().join("away")).unwrap();
    // A step that is not a move keeps the look away. It would come last.
    entry.steps.insert(0, Step::Created { path: dir.path().join("other") });
    assert!(!handles(&entry, ""));
    let error = undo(&entry).1.unwrap_err();
    entry.steps.remove(0);
    let place = &staged(&entry)[1];
    assert_eq!((text(place), error.where_.as_str()), ("b".into(), "undo"));
    assert_eq!(error.msg, format!("item not found\nfiles may remain under hidden names:\n{}", place.display()));
}

// The names come from the steps alone, so a drive that is gone or silent costs neither a name nor a wait.
#[test]
fn the_steps_tell_the_hidden_names() {
    let dir = TestDir::new("undo-staged-gone");
    let mut entry = renamed(&dir, &["b", "a", "d", "c"]);
    let failed = |path: &Path, msg: &str| FleaError { where_: "rename".into(), path: path.display().to_string(), msg: msg.into() };
    let places = staged(&entry);
    let many = |count| format!("{}* ({count} items)", dir.path().join(TEMP_PREFIX).display());
    for (done, left) in [(3, many(3)), (4, many(4)), (6, many(2)), (7, places[0].display().to_string())] {
        let said = name_hidden(&entry, done, failed(Path::new("x"), "gone"));
        assert_eq!((said.where_.as_str(), said.msg), ("undo", format!("gone\nfiles may remain under hidden names:\n{left}")), "{done}");
    }
    for done in [0, 8] {
        assert_eq!(name_hidden(&entry, done, failed(Path::new("x"), "gone")).msg, "gone");
    }
    // The first step failed at the name it went to: the file may be there already, unless the drive said no.
    assert!(name_hidden(&entry, 0, failed(&places[3], "gone")).msg.ends_with(&places[3].display().to_string()));
    for (msg, no) in [("already exists", true), ("permission denied", true), ("the drive is read-only", true), ("the drive is full", true), ("storage quota exceeded", true), ("the drive could not read or write the data", false), ("not connected", false)] {
        assert_eq!(name_hidden(&entry, 0, failed(&places[3], msg)).msg == msg, no, "{msg}");
        // The look at the item after its rename failed, so the item is there.
        let looked = FleaError { where_: "journal".into(), ..failed(&places[3], msg) };
        assert!(name_hidden(&entry, 0, looked).msg.ends_with(&places[3].display().to_string()), "{msg}");
    }
    entry.op = "move".into();
    assert_eq!(name_hidden(&entry, 3, failed(Path::new("x"), "gone")).msg, "gone");
}
