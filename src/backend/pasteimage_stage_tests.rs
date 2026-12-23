//! A pasted image's staging folder: swapped under the paste, it gives away nothing and takes nothing.
use super::*;
use crate::backend::opsreq::destdir::test_hook;
use crate::backend::renamecompat::{test_fail_hard_link, test_fail_renameat2, EOPNOTSUPP};
use crate::backend::testdir::TestDir;
use crate::backend::undo::privatedir::faults;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

// The staging folder changes hands: ours goes aside, and a folder with a file of the same name takes its place.
fn give_staging_away(dest: &Path) -> PathBuf {
    let private = std::fs::read_dir(dest)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().contains(".flea-private-"))
        .expect("a paste stages in a private folder");
    let mode = private.symlink_metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    std::fs::rename(&private, dest.join("aside")).unwrap();
    std::fs::create_dir(&private).unwrap();
    std::fs::write(private.join("a.png"), "sentinel").unwrap();
    private
}

// The barriers at the image's name: it is written and not published, and its cleanup has checked the staged file.
#[test]
fn a_swap_of_the_staging_folder_is_never_published_nor_deleted() {
    for (fails, barrier) in [(false, 1), (true, 1), (true, 2)] {
        let d = TestDir::new("pasteimage-staged");
        let dest = d.dir("dest");
        let image = dest.join("a.png");
        let (tell, told) = std::sync::mpsc::channel();
        let shared = dest.clone();
        test_hook::after_check(&image, barrier, move || {
            tell.send(give_staging_away(&shared)).unwrap();
        });
        if fails {
            test_fail_renameat2(EIO);
        }
        let argv = ["sh", "-c", "printf 'PNGDATA'"].map(str::to_string);
        let (line, entry) = execute(&dest, "a.png", &argv);
        let taken = told.try_recv().expect("the barrier was reached");
        assert_eq!(
            std::fs::read(taken.join("a.png")).unwrap(),
            b"sentinel",
            "{fails} {barrier}"
        );
        let aside = std::fs::read_dir(dest.join("aside")).unwrap().count();
        assert_eq!(aside, 0, "the paste's own staging file is gone");
        assert_eq!(entry.is_none(), fails, "{line}");
        assert_eq!(line.contains(r#""t":"error""#), fails, "{line}");
        let landed = std::fs::read(&image).ok();
        assert_eq!(landed.as_deref(), (!fails).then_some(&b"PNGDATA"[..]));
    }
}

const EIO: i32 = 5;
const ENOSPC: i32 = 28;

fn paste(dest: &Path) -> (String, Option<Entry>) {
    let argv = ["sh", "-c", "printf 'PNGDATA'"].map(str::to_string);
    execute(dest, "a.png", &argv)
}

// The image landed once, is journaled once, and its line says where the name that would not go is.
#[test]
fn an_image_that_keeps_a_second_name_is_made_with_a_note_and_never_pasted_twice() {
    let d = TestDir::new("pasteimage-twin");
    let dest = d.dir("dest");
    test_fail_renameat2(EOPNOTSUPP);
    faults::UNLINK.set(Some(EIO));
    let (line, entry) = paste(&dest);
    assert!(line.starts_with(r#"{"t":"made","ok":true,"#), "{line}");
    let doc = jsondoc::parse(&line).unwrap();
    let note = doc.get("note").and_then(Json::as_str).unwrap();
    let (_, kept) = note.split_once("was kept as ").unwrap();
    assert_eq!(std::fs::read(kept).unwrap(), b"PNGDATA");
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 2, "one image");
    let mut journal = crate::backend::undo::Journal::new();
    journal.push(entry.unwrap());
    journal.undo().unwrap();
    assert!(dest.join("a.png").symlink_metadata().is_err());
}

// Nothing landed: the line gives the drive's own reason and where the unfinished image is.
#[test]
fn an_image_that_fails_says_the_reason_and_where_the_stage_stayed() {
    for unread in [false, true] {
        let d = TestDir::new("pasteimage-kept");
        let dest = d.dir("dest");
        if unread {
            faults::IDENTIFY.set(Some(EIO));
        } else {
            test_fail_renameat2(EOPNOTSUPP);
            test_fail_hard_link(Some(ENOSPC));
            faults::UNLINK.set(Some(EIO));
        }
        let (line, entry) = paste(&dest);
        assert!(entry.is_none());
        let msg = crate::json::field_str(&line, "msg").unwrap();
        let errno = if unread { EIO } else { ENOSPC };
        assert!(msg.contains(&format!("os error {errno}")), "{msg}");
        let (_, kept) = msg.split_once("image was kept as ").unwrap();
        assert!(Path::new(kept).symlink_metadata().is_ok(), "{kept}");
    }
}
