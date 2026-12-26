// Moves off a share: the source is asked for again right before it goes.
use super::*;
use crate::backend::statx::fresh::fake::FAR;

// The mount is named by its magic first, as a copy reads it off its open source.
#[test]
fn a_move_off_a_share_keeps_what_another_computer_saved_at_the_source() {
    for (fstype, magic) in [("nfs4", 0x6969), ("fuse.sshfs", 0x65735546)] {
        for folder in [false, true] {
            let d = TestDir::new("move-fresh");
            let _mount = mounted(d.path(), fstype);
            let (from, theirs): (PathBuf, PathBuf) = if folder {
                let from = d.dir("from");
                d.dir("from/sub");
                (from, d.file("from/sub/a.txt", "mine"))
            } else {
                let from = d.file("from.txt", "mine");
                (from.clone(), from)
            };
            saved_when_asked(&theirs);
            let moved = move_off(magic, &from, &d.join("to"));
            assert_eq!(text(&theirs), THEIRS, "{fstype} {folder}");
            assert!(moved.is_err(), "{fstype} {folder}");
        }
    }
}

// A folder of links alone has no file whose open tells which share it is on.
#[test]
fn a_moved_folder_of_links_keeps_what_another_computer_saved_at_one() {
    for (fstype, magic) in [("nfs4", 0x6969), ("fuse.sshfs", 0x65735546)] {
        for inside in ["", "sub"] {
            let d = TestDir::new("move-fresh-links");
            let _mount = mounted(d.path(), fstype);
            let from = d.dir("from");
            std::fs::create_dir_all(from.join(inside)).unwrap();
            let theirs = from.join(inside).join("link");
            symlink("nowhere", &theirs).unwrap();
            saved_when_asked(&theirs);
            let moved = move_off(magic, &from, &d.join("to"));
            assert_eq!(text(&theirs), THEIRS, "{fstype} {inside}: {moved:?}");
            assert!(moved.is_err(), "{fstype} {inside}");
        }
    }
}

// Nobody else is on that share, so the second name of a link must not be taken for a change.
#[test]
fn links_come_off_a_server_that_follows_them() {
    let d = TestDir::new("move-fresh-follows");
    let _mount = mounted(d.path(), "fuse.sshfs");
    let from = d.dir("from");
    d.file("from/real.txt", "mine");
    d.dir("from/sub");
    symlink("nowhere", from.join("broken")).unwrap();
    symlink("real.txt", from.join("latest")).unwrap();
    symlink("sub", from.join("folder")).unwrap();
    // A file and a folder outside the mount: the server finds them, this computer does not.
    symlink(format!("{FAR}/real.txt"), from.join("outside")).unwrap();
    symlink(format!("{FAR}/sub"), from.join("outside-folder")).unwrap();
    for manifest in [true, false] {
        let copy = d.join("copy");
        let mut journal = copied(&from, &copy, manifest);
        let _server = serve(&copy, Quirk::Follows);
        journal.undo().unwrap();
        assert!(!copy.exists(), "{manifest}");
    }
    let _server = serve(&from, Quirk::Follows);
    let to = d.join("to");
    move_off(0x65735546, &from, &to).unwrap();
    assert!(!from.exists());
    assert_eq!((names(&to).len(), text(&to.join("latest"))), (7, "mine".into()));
    // A newer file is still told from what the link leads to.
    let theirs = to.join("latest");
    let _server = serve(&to, Quirk::Follows);
    saved_when_asked(&theirs);
    move_off(0x65735546, &to, &d.join("again")).unwrap_err();
    assert_eq!(text(&theirs), THEIRS);
}

// Such a server refuses the second name as one that follows links does for a link to a folder, but not one of a link made here.
#[test]
fn a_newer_link_of_another_user_stays() {
    for manifest in [Some(true), Some(false), None] {
        let d = TestDir::new("move-fresh-other-owner");
        let _mount = mounted(d.path(), "fuse.sshfs");
        let from = d.dir("from");
        symlink("old1", from.join("latest")).unwrap();
        let copy = d.join("copy");
        let journal = manifest.map(|manifest| copied(&from, &copy, manifest));
        let there = if manifest.is_some() { &copy } else { &from };
        let latest = there.join("latest");
        let _server = serve(there, Quirk::Denies);
        after_check(&latest.with_extension("asked"), 1, {
            let latest = latest.clone();
            move || {
                std::fs::remove_file(&latest).unwrap();
                symlink("new1", &latest).unwrap();
            }
        });
        match journal {
            Some(mut journal) => assert!(journal.undo().is_err(), "{manifest:?}"),
            None => assert!(move_off(0x65735546, &from, &d.join("to")).is_err()),
        }
        assert_eq!(std::fs::read_link(&latest).unwrap(), Path::new("new1"), "{manifest:?}");
        assert_eq!(names(there), ["latest"], "{manifest:?}");
    }
}

// Without that answer nobody knows whose link is there, so it stays.
#[test]
fn a_link_stays_when_the_server_cannot_be_asked_about_one_made_here() {
    for (quirk, left) in [(Quirk::NoSymlinks, 0), (Quirk::Keeps, 1)] {
        for undo in [true, false] {
            let d = TestDir::new("move-fresh-no-answer");
            let _mount = mounted(d.path(), "fuse.sshfs");
            let from = d.dir("from");
            symlink(".", from.join("folder")).unwrap();
            let copy = d.join("copy");
            let mut journal = copied(&from, &copy, true);
            let there = if undo { &copy } else { &from };
            let _servers = [Quirk::Follows, quirk].map(|quirk| serve(there, quirk));
            let kept = if undo { journal.undo().map(drop) } else { move_off(0x65735546, &from, &d.join("to")) }.unwrap_err();
            assert!(there.join("folder").is_symlink(), "{quirk:?} {undo}");
            let asked: Vec<_> = names(there).into_iter().filter(|name| name != "folder").collect();
            assert_eq!(asked.len(), left, "{quirk:?} {undo}");
            assert!(asked.iter().all(|name| kept.msg.contains(name)), "{quirk:?} {undo}: {}", kept.msg);
        }
    }
}

// The copy does not hold the newer file, so the message must not send the user there.
#[test]
fn a_move_that_stops_at_a_newer_file_says_that_the_rest_stays() {
    let d = TestDir::new("move-fresh-says");
    let _mount = mounted(d.path(), "fuse.sshfs");
    let from = d.dir("from");
    let links = ["a", "b"].map(|name| from.join(name));
    for (at, other) in [(0, 1), (1, 0)].map(|(at, other)| (links[at].clone(), links[other].clone())) {
        symlink("nowhere", &at).unwrap();
        after_check(&at.with_extension("asked"), 1, move || {
            if other.symlink_metadata().is_err() {
                std::fs::remove_file(&at).unwrap();
                std::fs::write(&at, THEIRS).unwrap();
            }
        });
    }
    let _server = serve(&from, Quirk::NoLinkOfLinks);
    let stopped = move_off(0x65735546, &from, &d.join("to")).unwrap_err();
    assert_eq!(names(&from).len(), 1);
    assert!(stopped.msg.ends_with("part of it was removed, and the rest stays where it was"), "{}", stopped.msg);
}

// The source is looked at again right before it goes. When that look fails, the copy may hold somebody else's files by now.
#[test]
fn a_move_off_a_share_that_stops_at_a_look_keeps_both_folders() {
    for (fstype, magic) in [("nfs4", 0x6969), ("fuse.sshfs", 0x65735546)] {
        for rename in [false, true] {
            let d = TestDir::new("move-fresh-stops");
            let (from, to) = (d.dir("from"), d.join("to"));
            let (source, theirs) = (d.file("from/a.txt", "mine"), to.join("independent.txt"));
            let _mount = mounted(d.path(), fstype);
            let nfs = fstype == "nfs4";
            let _server = (!nfs).then(|| serve(&from, Quirk::Fails));
            after_check(&source.with_extension("asked"), 1, {
                let (source, theirs) = (source.clone(), theirs.clone());
                move || {
                    std::fs::write(theirs, THEIRS).unwrap();
                    if nfs {
                        std::fs::write(source, "edited").unwrap();
                    }
                }
            });
            crate::backend::fsinfo::test_magic(Some(magic));
            let stopped = match rename {
                true => crate::backend::renamecompat::copy_then_remove(&from, &to),
                false => move_off(magic, &from, &to),
            };
            crate::backend::fsinfo::test_magic(None);
            let crate::error::FleaError { where_, msg, .. } = stopped.unwrap_err();
            // This kind makes the window show the message and read the folder again.
            assert_eq!(where_, if rename { "rename-stranded" } else { "move" }, "{fstype}");
            assert!(msg.ends_with("; both kept"), "{fstype} {rename}: {msg}");
            assert_eq!(text(&theirs), THEIRS, "{fstype} {rename}");
            assert_eq!(text(&to.join("a.txt")), "mine", "{fstype} {rename}");
            assert_eq!(text(&source), if nfs { "edited" } else { "mine" }, "{rename}");
        }
    }
}

pub(super) fn move_off(magic: i64, from: &Path, to: &Path) -> Result<(), crate::error::FleaError> {
    let (cancel, mut sink) = (AtomicBool::new(false), |_, _| {});
    let mut p = Progress {
        cancel: &cancel,
        on_bytes: &mut sink,
        partial: None,
        tree: None,
        manifest: None,
        durability: None,
        for_move: true,
    };
    crate::backend::fsinfo::test_magic(Some(magic));
    test_force_exdev(true);
    let moved = crate::backend::copyfile::move_any(from, to, &mut p);
    test_force_exdev(false);
    crate::backend::fsinfo::test_magic(None);
    // Undo deletes what a move journals as a copy, and by then that can be somebody else's.
    assert_eq!(p.partial, None, "{moved:?}");
    moved
}

// Taking a file out needs only the folder, so a move of another user's file goes by the old look. Undo keeps such a file.
#[test]
fn a_file_of_another_user_on_sshfs_still_moves_and_undo_keeps_it() {
    let d = TestDir::new("move-fresh-denied");
    let (from, to) = (d.dir("from"), d.join("to"));
    d.file("from/mine.txt", "mine");
    d.dir("from/sub");
    let source = d.file("from/sub/a.txt", "of another user");
    let _mount = mounted(d.path(), "fuse.sshfs");
    for (name, manifest) in [("listed", true), ("walked", false)] {
        let copy = d.join(name);
        let mut journal = copied(&from, &copy, manifest);
        let _server = serve(&copy.join("sub"), Quirk::Denies);
        assert!(journal.undo().is_err(), "{name}");
        assert_eq!(text(&copy.join("sub/a.txt")), "of another user", "{name}");
    }
    let _server = serve(&from.join("sub"), Quirk::Denies);
    let theirs = to.join("independent.txt");
    after_check(&source.with_extension("asked"), 1, {
        let theirs = theirs.clone();
        move || std::fs::write(theirs, THEIRS).unwrap()
    });
    move_off(0x65735546, &from, &to).unwrap();
    assert!(!from.exists());
    assert_eq!((text(&to.join("sub/a.txt")), text(&theirs)), ("of another user".into(), THEIRS.into()));
}
