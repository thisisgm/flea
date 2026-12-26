// Which entries the staged Undo takes, by drive and by what a later move wrote into them.
use super::*;

// The mount table as if the test folder were a drive of this kind.
fn mounted(dir: &TestDir, fstype: &str) -> String {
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
        if temporary(to) {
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
    let [now, proc] = [dir.path().join("a"), "/proc".into()].map(|path| look(&path, "").unwrap());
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
        let was = seen(look(&a, "").unwrap());
        std::fs::copy(&a, &new).unwrap();
        std::fs::rename(&new, &a).unwrap();
        entry.rebase(&was, &seen(look(&a, "").unwrap()));
        assert!(handles(&entry, &mounted(&dir, "nfs4")) && handles(&entry, &mounted(&dir, "xfs")));
        assert!(!gone || std::fs::rename(&b, dir.path().join("away")).is_ok());
        run(&entry, "", &mut |_, _| {}).unwrap_err();
        assert_eq!(hidden(&dir), 0, "{gone} {born}");
        let kept = ["a", "b", "away"].map(|name| std::fs::read_to_string(dir.path().join(name)).ok());
        let want = if gone { [Some("b"), None, Some("a")] } else { [Some("a"), Some("b"), None] };
        assert_eq!(kept.each_ref().map(Option::as_deref), want);
    }
}

// The step by step Undo leaves files hidden when one is missing, but never without saying where, in one line for each folder.
#[test]
fn a_failed_step_by_step_undo_names_what_it_left_hidden() {
    for case in ["quiet", "somebody else's file", "no answer"] {
        let dir = TestDir::new("undo-staged-named");
        let mut entry = renamed(&dir, &["b", "a"]);
        let places = staged(&entry);
        std::fs::rename(dir.path().join("b"), dir.path().join("away")).unwrap();
        match case {
            "somebody else's file" => std::fs::write(&places[0], "theirs").unwrap(),
            "no answer" => FAILED_LOOKS.set(1),
            _ => {}
        }
        // A step that is not a move keeps the staged Undo away. It would come last.
        entry.steps.insert(0, Step::Created { path: dir.path().join("other") });
        assert!(!handles(&entry, ""));
        let mut journal = crate::backend::undo::Journal::new();
        let error = super::super::super::run_undo_pass(&mut journal, &entry, "", false).result.unwrap_err();
        assert_eq!((text(&places[1]), error.where_.as_str(), FAILED_LOOKS.get()), ("b".into(), "undo", 0), "{case}");
        let left = match case {
            "no answer" => two_left(&dir),
            _ => format!("\n{LEFT}:\n{}", places[1].display()),
        };
        assert_eq!(error.msg, format!("item not found{left}"), "{case}");
    }
}

// A share that is unmounted in the middle answers that nothing is there. What the steps did still tells the names.
#[test]
fn a_drive_that_is_gone_does_not_hide_the_names() {
    let dir = TestDir::new("undo-staged-gone");
    let entry = renamed(&dir, &["b", "a", "d", "c"]);
    let said = |done| name_hidden(&entry, done, "", replaced(Path::new("x"))).msg;
    let line = |count| format!("{}* ({count} items)", dir.path().join(TEMP_PREFIX).display());
    for (done, left) in [(3, line(3)), (4, line(4)), (6, line(2)), (7, staged(&entry)[0].display().to_string())] {
        assert!(said(done).ends_with(&format!("{LEFT}:\n{left}")), "{done} {}", said(done));
    }
    assert!(!said(0).contains(LEFT) && !said(8).contains(LEFT));
}
