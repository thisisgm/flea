// Undo of a pasted image takes back that image and nothing that took its name.
use super::*;
use crate::backend::opsreq::destdir::test_hook;
use crate::backend::testdir::TestDir;
use crate::backend::undo::ItemIdentity;

// Pastes one image and gives back the journal that holds it and the path it landed at.
fn pasted(d: &TestDir) -> (crate::backend::undo::Journal, std::path::PathBuf) {
    let dest = d.dir("dest");
    let argv = ["sh", "-c", "printf 'PNGDATA'"].map(str::to_string);
    let (line, entry) = execute(&dest, "a.png", &argv);
    assert!(line.contains(r#""t":"made""#), "{line}");
    let mut journal = crate::backend::undo::Journal::new();
    journal.push(entry.unwrap());
    (journal, dest.join("a.png"))
}

#[test]
fn undo_removes_the_image_it_pasted_and_redo_is_refused() {
    let d = TestDir::new("pasteimage-undo");
    let (mut journal, image) = pasted(&d);
    journal.undo().unwrap();
    assert!(
        image.symlink_metadata().is_err(),
        "undo removes the pasted image"
    );
    let never = std::sync::atomic::AtomicBool::new(false);
    let (tx, _answers) = std::sync::mpsc::channel();
    assert!(
        journal.redo(1, &never, &tx).is_err(),
        "the bytes left with the clipboard"
    );
    assert!(
        image.symlink_metadata().is_err(),
        "a refused redo makes no empty file"
    );
}

// Whatever took the image's name since the paste is not the image, and an edited image is no longer it either.
#[test]
fn undo_refuses_when_the_pasted_image_is_no_longer_what_holds_its_name() {
    for taken in ["file", "folder", "link", "edited"] {
        let d = TestDir::new("pasteimage-undo-taken");
        let (mut journal, image) = pasted(&d);
        let kept = d.join("kept.png");
        d.assert_contains(&image);
        if taken != "edited" {
            std::fs::rename(&image, &kept).unwrap();
        }
        match taken {
            "folder" => std::fs::create_dir(&image).unwrap(),
            "link" => std::os::unix::fs::symlink(&kept, &image).unwrap(),
            // Seven bytes as before, so only the item itself tells them apart.
            "file" => std::fs::write(&image, "PNGDATA").unwrap(),
            _ => std::fs::write(&image, "a longer drawing").unwrap(),
        }
        assert!(journal.undo().is_err(), "{taken} was undone");
        assert!(
            image.symlink_metadata().is_ok(),
            "undo removed the {taken} that took the name"
        );
    }
}

// The worker stops right after the rename, someone draws on the image, and undo must not take that drawing for the paste.
#[test]
fn an_edit_right_after_publication_is_never_adopted_by_the_journal() {
    use std::io::Write as _;
    let d = TestDir::new("pasteimage-undo-published");
    let image = d.dir("dest").join("a.png");
    let edited = image.clone();
    // The first step at the image's name is before the rename, the second right after it.
    test_hook::after_check(&image, 2, move || {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&edited)
            .unwrap();
        file.write_all(b" and a drawing").unwrap();
    });
    let (mut journal, image) = pasted(&d);
    assert!(journal
        .undo()
        .unwrap_err()
        .msg
        .contains("changed since creation"));
    assert_eq!(std::fs::read(&image).unwrap(), b"PNGDATA and a drawing");
}

// The identity check passed, and another item takes the name before the image is removed.
#[test]
fn undo_keeps_an_item_that_took_the_name_after_its_check() {
    let d = TestDir::new("pasteimage-undo-late");
    let (mut journal, image) = pasted(&d);
    let (from, kept) = (image.clone(), d.join("kept.png"));
    d.assert_contains(&image);
    test_hook::after_check(&image, 1, move || {
        std::fs::rename(&from, &kept).unwrap();
        std::fs::write(&from, "PNGDATA").unwrap();
    });
    assert!(journal.undo().unwrap_err().msg.contains("left it in place"));
    assert_eq!(
        std::fs::read(&image).unwrap(),
        b"PNGDATA",
        "the sentinel stays"
    );
    assert_eq!(std::fs::read(d.join("kept.png")).unwrap(), b"PNGDATA");
    let left = std::fs::read_dir(d.join("dest")).unwrap().count();
    assert_eq!(left, 1, "no claim stays behind");
}

// New File's identity can be read after a writer has started, so only an empty file is ever taken back.
#[test]
fn undo_refuses_a_new_file_that_holds_bytes_even_when_its_identity_matches() {
    let d = TestDir::new("newfile-undo-filled");
    let path = d.file("new.txt", "typed already");
    let identity = ItemIdentity::inspect(&path).unwrap();
    let mut journal = crate::backend::undo::Journal::new();
    journal.push(Entry {
        op: "newfile".to_string(),
        steps: vec![Step::MadeFile {
            path: path.clone(),
            identity,
        }],
    });
    assert!(journal
        .undo()
        .unwrap_err()
        .msg
        .contains("changed since creation"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "typed already");
}
