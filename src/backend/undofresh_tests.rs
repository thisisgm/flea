// Another computer saves at a name just as the server is asked about it, so only the answer of the server shows it.
use crate::backend::copyfile::{copy_any, test_force_exdev, Progress};
use crate::backend::copymanifest;
use crate::backend::iomount::{self, BodyGuard};
use crate::backend::opsreq::destdir::test_hook::after_check;
use crate::backend::statx::fresh::fake::{serve, Quirk};
use crate::backend::statx::fresh::Share;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_partial, Entry, ItemIdentity, Journal, Step};
use std::os::unix::fs::{symlink, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[path = "undofresh_move_tests.rs"]
mod moves;
use moves::move_off;
#[path = "undofresh_second_tests.rs"]
mod second;

const SHARES: [&str; 3] = ["nfs", "nfs4", "fuse.sshfs"];
const THEIRS: &str = "a newer file from another computer";

fn mounted(at: &Path, fstype: &str) -> BodyGuard {
    let device = crate::backend::mountinfo::dev_majmin(at.metadata().unwrap().dev());
    iomount::test_hold_body(format!(
        "1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {device} / {} rw - {fstype} nas:/ rw\n",
        at.display()
    ))
}

// Runs as the server is asked about this name. A plain stat goes on answering the old file until that question is out.
fn saved_when_asked(at: &Path) {
    let to = at.to_path_buf();
    after_check(&at.with_extension("asked"), 1, move || {
        let new = to.with_extension("new");
        std::fs::write(&new, THEIRS).unwrap();
        std::fs::rename(&new, &to).unwrap();
    });
}

fn text(at: &Path) -> String {
    std::fs::read_to_string(at).unwrap_or_else(|e| format!("LOST: {e}"))
}

fn copy(from: &Path, to: &Path, manifest: bool) -> Option<copymanifest::Handle> {
    let (cancel, mut sink) = (AtomicBool::new(false), |_, _| {});
    let mut p = Progress {
        cancel: &cancel,
        on_bytes: &mut sink,
        partial: None,
        tree: None,
        manifest: manifest.then(|| copymanifest::writer_for(from, to).unwrap()),
        durability: None,
        for_move: false,
        copied_entries: 0,
    };
    copy_any(from, to, &mut p).unwrap();
    p.manifest.map(|writer| writer.finish().unwrap().unwrap())
}

fn journal(op: &str, step: Step) -> Journal {
    let mut journal = Journal::new();
    journal.push(Entry { op: op.into(), steps: vec![step] });
    journal
}

fn copied(from: &Path, to: &Path, manifest: bool) -> Journal {
    let source = ItemIdentity::inspect(from).unwrap();
    let handle = copy(from, to, manifest);
    journal("copy", copied_partial(from, to, source, handle).unwrap())
}

#[test]
fn undo_of_a_copied_file_keeps_what_another_computer_saved_there() {
    for fstype in SHARES {
        let d = TestDir::new("undo-fresh-file");
        let (from, to) = (d.file("from.txt", "mine"), d.join("to.txt"));
        let _mount = mounted(d.path(), fstype);
        let mut journal = copied(&from, &to, false);
        saved_when_asked(&to);
        let undone = journal.undo();
        assert_eq!(text(&to), THEIRS, "{fstype}");
        assert!(undone.unwrap_err().msg.contains("changed since"), "{fstype}");
    }
}

#[test]
fn undo_of_a_copied_link_keeps_what_another_computer_saved_there() {
    for fstype in SHARES {
        let d = TestDir::new("undo-fresh-link");
        let (from, to) = (d.join("from"), d.join("to"));
        symlink("nowhere", &from).unwrap();
        let _mount = mounted(d.path(), fstype);
        let mut journal = copied(&from, &to, false);
        saved_when_asked(&to);
        assert!(journal.undo().is_err(), "{fstype}");
        assert_eq!(text(&to), THEIRS, "{fstype}");
    }
}

// A look on sshfs answers the remembered inode number, so only the length and the date tell one link from another.
#[test]
fn undo_of_a_copied_folder_keeps_a_link_that_another_computer_made_in_it() {
    for manifest in [true, false] {
        let d = TestDir::new("undo-fresh-newer-link");
        let (from, to) = (d.dir("from"), d.join("to"));
        symlink("old", from.join("link")).unwrap();
        let _mount = mounted(d.path(), "fuse.sshfs");
        let mut journal = copied(&from, &to, manifest);
        let link = to.join("link");
        after_check(&link.with_extension("asked"), 1, {
            let link = link.clone();
            move || {
                std::fs::remove_file(&link).unwrap();
                symlink("a newer target", &link).unwrap();
            }
        });
        let _ = journal.undo();
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("a newer target"), "{manifest}");
    }
}

#[test]
fn undo_of_a_copied_folder_keeps_what_another_computer_saved_in_it() {
    for fstype in SHARES {
        for manifest in [true, false] {
            let d = TestDir::new("undo-fresh-folder");
            let (from, to) = (d.dir("from"), d.join("to"));
            d.dir("from/sub");
            d.file("from/sub/a.txt", "mine");
            d.file("from/b.txt", "mine");
            let _mount = mounted(d.path(), fstype);
            let mut journal = copied(&from, &to, manifest);
            let theirs = to.join("sub/a.txt");
            saved_when_asked(&theirs);
            let undone = journal.undo();
            assert_eq!(text(&theirs), THEIRS, "{fstype} {manifest}");
            assert!(undone.is_err(), "{fstype} {manifest}");
        }
    }
}

#[test]
fn undo_of_a_new_file_keeps_what_another_computer_saved_there() {
    for fstype in SHARES {
        for op in ["mkfile", crate::backend::undo::PASTE_OP] {
            let d = TestDir::new("undo-fresh-new");
            let path = d.file("new.txt", if op == "mkfile" { "" } else { "pasted" });
            let _mount = mounted(d.path(), fstype);
            let identity = ItemIdentity::inspect(&path).unwrap();
            let mut journal = journal(op, Step::MadeFile { path: path.clone(), identity });
            saved_when_asked(&path);
            assert!(journal.undo().is_err(), "{fstype} {op}");
            assert_eq!(text(&path), THEIRS, "{fstype} {op}");
        }
    }
}

#[test]
fn an_untouched_item_on_a_share_is_still_undone_and_leaves_nothing() {
    for (fstype, manifest) in SHARES.into_iter().flat_map(|share| [(share, true), (share, false)]) {
        let d = TestDir::new("undo-fresh-untouched");
        let (from, to) = (d.dir("from"), d.join("to"));
        d.dir("from/sub");
        d.file("from/sub/a.txt", "mine");
        symlink("nowhere", from.join("link")).unwrap();
        let _mount = mounted(d.path(), fstype);
        copied(&from, &to, manifest).undo().unwrap();
        assert_eq!(names(d.path()), [".flea-test-sandbox", "from"], "{fstype} {manifest}");
    }
}

fn names(at: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(at).unwrap().flatten();
    let mut names: Vec<_> = entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_look_on_sshfs_answers_the_item_and_leaves_no_second_name() {
    let d = TestDir::new("fresh-look-sshfs");
    let (file, link) = (d.file("a.txt", "mine"), d.join("link"));
    symlink("nowhere", &link).unwrap();
    let before = names(d.path());
    for at in [&file, &link] {
        let (seen, ino) = Share::Sshfs.look(at, false).unwrap();
        let there = at.symlink_metadata().unwrap();
        assert_eq!((ino, seen.len()), (there.ino(), there.len()));
    }
    assert!(Share::Sshfs.look(&d.join("gone"), false).is_err());
    assert_eq!(names(d.path()), before);
}

// fs.protected_hardlinks lets no user link a symlink of another owner, and sshfs shows the owner on the server.
#[test]
fn a_copied_link_that_takes_no_second_name_is_undone_and_a_newer_file_stays() {
    for theirs in [false, true] {
        for manifest in [None, Some(true), Some(false)] {
            let d = TestDir::new("undo-fresh-protected");
            let _mount = mounted(d.path(), "fuse.sshfs");
            let from = if manifest.is_some() { d.dir("from") } else { d.join("from") };
            let link = |at: &Path| if manifest.is_some() { at.join("link") } else { at.to_path_buf() };
            symlink("nowhere", link(&from)).unwrap();
            let to = d.join("to");
            let mut journal = copied(&from, &to, manifest == Some(true));
            let _server = serve(d.path(), Quirk::NoLinkOfLinks);
            if theirs {
                saved_when_asked(&link(&to));
            }
            let undone = journal.undo();
            assert_eq!(undone.is_err(), theirs, "{manifest:?}: {undone:?}");
            assert_eq!(to.symlink_metadata().is_ok(), theirs, "{manifest:?}");
            assert!(!theirs || text(&link(&to)) == THEIRS, "{manifest:?}");
        }
    }
}

// The folder of the copy takes no second name, as on a server without hard links.
#[test]
fn an_sshfs_mount_without_hard_links_refuses_undo_and_still_moves() {
    for manifest in [None, Some(true), Some(false)] {
        let d = TestDir::new("undo-fresh-no-links");
        let _mount = mounted(d.path(), "fuse.sshfs");
        let from = if manifest.is_some() { d.dir("from") } else { d.file("from", "mine") };
        let file = |at: &Path| if manifest.is_some() { at.join("a.txt") } else { at.to_path_buf() };
        std::fs::write(file(&from), "mine").unwrap();
        let to = d.join("to");
        let mut journal = copied(&from, &to, manifest == Some(true));
        let no_links = serve(d.path(), Quirk::NoLinks);
        let undone = journal.undo();
        assert!(undone.is_err() && text(&file(&to)) == "mine", "{manifest:?}: {undone:?}");
        assert_eq!(undone.unwrap_err().where_, "undo", "{manifest:?}");
        let there = d.join("moved");
        let moved = move_off(0x65735546, &from, &there);
        drop(no_links);
        moved.unwrap();
        assert!(!from.exists() && text(&file(&there)) == "mine", "{manifest:?}");
    }
}

#[test]
fn a_look_on_sshfs_never_removes_a_second_name_that_somebody_else_has() {
    let d = TestDir::new("fresh-look-taken");
    let file = d.file("a.txt", "mine");
    let _server = serve(d.path(), Quirk::Taken);
    Share::Sshfs.look(&file, false).unwrap_err();
    let left: Vec<_> = names(d.path()).into_iter().filter(|name| name.starts_with(".flea-asked-")).collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(text(&d.join(&left[0])), "somebody else's");
}

#[test]
fn a_second_name_that_cannot_be_removed_is_named() {
    let d = TestDir::new("fresh-look-keeps");
    let _mount = mounted(d.path(), "fuse.sshfs");
    let path = d.file("new.txt", "");
    let identity = ItemIdentity::inspect(&path).unwrap();
    let _server = serve(d.path(), Quirk::Keeps);
    let refused = journal("mkfile", Step::MadeFile { path, identity }).undo().unwrap_err();
    let now = names(d.path());
    let second = now.iter().find(|name| name.starts_with(".flea-asked-")).unwrap();
    assert!(refused.msg.contains(second.as_str()), "{}", refused.msg);
}

// On a server that follows links the second name is a file, and only a stat can find it here.
#[test]
fn a_second_name_in_a_folder_that_cannot_be_listed_is_removed_or_named() {
    for quirks in [&[Quirk::Follows][..], &[Quirk::Follows, Quirk::Keeps], &[Quirk::Fails]] {
        let d = TestDir::new("fresh-look-unlisted");
        let (from, folder) = (d.join("from"), d.dir("folder"));
        symlink(d.file("real.txt", "mine"), &from).unwrap();
        let _mount = mounted(d.path(), "fuse.sshfs");
        let mut journal = copied(&from, &folder.join("link"), false);
        let _server: Vec<_> = quirks.iter().map(|quirk| serve(&folder, *quirk)).collect();
        let mode = |mode| std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        mode(0o300);
        let undone = journal.undo();
        mode(0o700);
        let now = names(&folder);
        let left: Vec<_> = now.iter().filter(|name| name.starts_with(".flea-asked-")).collect();
        assert_eq!(left.len(), usize::from(quirks.contains(&Quirk::Keeps)), "{quirks:?}: {now:?}");
        assert_eq!(undone.is_ok(), quirks == [Quirk::Follows], "{quirks:?}: {undone:?}");
        assert_eq!(now.is_empty(), undone.is_ok(), "{quirks:?}: {now:?}");
        let said = undone.map_or_else(|refused| refused.msg, |_| ".flea-asked-".into());
        assert!(said.contains(left.first().map_or(".flea-asked-", |name| name.as_str())), "{quirks:?}: {said}");
    }
}

// Each look would leave one more, so there is one at most, and the reply names it.
#[test]
fn undo_of_a_copied_folder_stops_at_the_first_second_name_that_stays() {
    for manifest in [true, false] {
        let d = TestDir::new("undo-fresh-stops");
        let (from, to) = (d.dir("from"), d.join("to"));
        d.file("from/a.txt", "mine");
        d.file("from/b.txt", "mine");
        let _mount = mounted(d.path(), "fuse.sshfs");
        let mut journal = copied(&from, &to, manifest);
        let _server = serve(&to, Quirk::Keeps);
        let refused = journal.undo().unwrap_err();
        let left: Vec<_> = names(&to).into_iter().filter(|name| name.starts_with(".flea-asked-")).collect();
        assert_eq!(left.len(), 1, "{manifest}: {left:?}");
        assert!(refused.msg.contains(&left[0]), "{manifest}: {}", refused.msg);
        assert_eq!((text(&to.join("a.txt")), text(&to.join("b.txt"))), ("mine".into(), "mine".into()));
    }
}

#[test]
fn a_probe_name_in_a_copied_folder_cannot_add_an_undo_error_row() {
    let d = TestDir::new("undo-fresh-probe-row");
    let (from, to) = (d.dir("from"), d.join("to"));
    let sub = "a\nundo: done\r\u{2028}\u{2029}";
    d.dir(&format!("from/{sub}"));
    d.file(&format!("from/{sub}/a.txt"), "mine");
    let _mount = mounted(d.path(), "fuse.sshfs");
    let mut journal = copied(&from, &to, true);
    let folder = to.join(sub);
    let _server = serve(&folder, Quirk::Keeps);

    let refused = journal.undo().unwrap_err();
    let second = names(&folder).into_iter().find(|name| name.starts_with(".flea-asked-")).unwrap();
    assert!(!refused.msg.contains(['\n', '\r', '\u{2028}', '\u{2029}']), "{:?}", refused.msg);
    assert!(refused.msg.contains(&format!("a\\nundo: done\\r\\u{{2028}}\\u{{2029}}/{second}")), "{}", refused.msg);
}

// In one of the two rounds the edited file comes before the look that leaves a name.
#[test]
fn a_second_name_that_stays_is_named_before_anything_else_undo_kept() {
    for (edited, stays) in [("one", "two"), ("two", "one")] {
        let d = TestDir::new("undo-fresh-first");
        let (from, to) = (d.dir("from"), d.join("to"));
        for sub in ["one", "two"] {
            d.dir(&format!("from/{sub}"));
            d.file(&format!("from/{sub}/a.txt"), "mine");
        }
        let _mount = mounted(d.path(), "fuse.sshfs");
        let mut journal = copied(&from, &to, true);
        std::fs::write(to.join(edited).join("a.txt"), THEIRS).unwrap();
        let _server = serve(&to.join(stays), Quirk::Keeps);
        let refused = journal.undo().unwrap_err();
        let left = names(&to.join(stays)).into_iter().find(|name| name.starts_with(".flea-asked-")).unwrap();
        assert!(refused.msg.contains(&left), "{stays}: {}", refused.msg);
    }
}

// sshfs -o follow_symlinks answers in these ways once another computer puts a link at a name that is broken or leads to a closed folder.
#[test]
fn undo_of_a_copied_folder_keeps_a_name_that_the_server_cannot_explain() {
    let denied = [Quirk::Broken, Quirk::Denies, Quirk::Keeps];
    for quirks in [&[Quirk::Hides][..], &[Quirk::Broken], &[Quirk::Broken, Quirk::Keeps], &denied[..2], &denied] {
        for manifest in [true, false] {
            let d = TestDir::new("undo-fresh-unclear");
            let (from, to) = (d.dir("from"), d.join("to"));
            d.file("from/a.txt", "mine");
            let _mount = mounted(d.path(), "fuse.sshfs");
            let mut journal = copied(&from, &to, manifest);
            let there = to.join("a.txt");
            let at = if quirks == [Quirk::Hides] { &there } else { &to };
            let server: Vec<_> = quirks.iter().map(|quirk| serve(at, *quirk)).collect();
            let undone = journal.undo();
            drop(server);
            assert_eq!(text(&there), "mine", "{quirks:?} {manifest}: {undone:?}");
            let left = names(&to).into_iter().find(|name| name.starts_with(".flea-asked-"));
            assert_eq!(left.is_some(), quirks.contains(&Quirk::Keeps), "{quirks:?} {manifest}");
            let said = format!("{undone:?}");
            assert!(left.is_none_or(|left| said.contains(&left)), "{manifest}: {said}");
        }
    }
}

#[test]
fn a_local_disk_is_not_asked() {
    for fstype in ["ext4", "btrfs", "cifs", "fuse.gvfsd-fuse", "vfat"] {
        let d = TestDir::new("undo-fresh-local");
        let (from, to) = (d.file("from.txt", "mine"), d.join("to.txt"));
        let _mount = mounted(d.path(), fstype);
        let mut journal = copied(&from, &to, false);
        after_check(&to.with_extension("asked"), 1, || panic!("asked"));
        journal.undo().unwrap();
        assert!(!to.exists(), "{fstype}");
    }
}

#[path = "undofresh_budget_tests.rs"]
mod budget_tests;
