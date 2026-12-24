use super::*;
use crate::backend::testdir::TestDir;
use crate::shelf::Shelf;
use crate::shelfidentity::token;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

fn shelf(tag: &str) -> (TestDir, Shelf) {
    let dir = TestDir::new(tag);
    let shelf = Shelf::at(dir.path());
    (dir, shelf)
}

fn stand_in(run: impl Fn(&[PathBuf]) -> (Vec<PathBuf>, usize, String) + 'static) {
    STAND_IN.with(|slot| *slot.borrow_mut() = Some(Rc::new(run)));
}

fn clear_stand_in() {
    STAND_IN.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn trash_refuses_empty_relative_root_home_and_parent_paths() {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let home_parent = format!("{home}/../etc/passwd");
    let home_dot = format!("{home}/./file");
    let good_path = format!("{home}/Downloads/report.pdf");
    assert!(validate_paths(&[]).unwrap_err().contains("at least one path"));
    for bad in ["", "relative/name", "/", home.as_str(), home_parent.as_str(), home_dot.as_str()] {
        assert!(validate_paths(&[bad.to_string()]).is_err(), "{bad} must be refused");
    }
    let good = validate_paths(std::slice::from_ref(&good_path)).unwrap();
    assert_eq!(good, vec![PathBuf::from(good_path)]);
}

#[test]
fn trashing_moves_the_file_and_takes_loose_and_pinned_references_out() {
    let (dir, shelf) = shelf("shelf-trash-pile");
    let loose = dir.file("loose.txt", "x").to_string_lossy().to_string();
    let pinned = dir.file("pinned.txt", "y").to_string_lossy().to_string();
    let kept = dir.file("kept.txt", "z").to_string_lossy().to_string();
    shelf.add(&[loose.clone(), kept.clone()]).unwrap();
    shelf.pin(std::slice::from_ref(&pinned), true).unwrap();
    let trash_root = TestDir::new("shelf-trash-boot");
    let target = trash_root.path().to_path_buf();
    stand_in(move |paths: &[PathBuf]| {
        let mut moved = Vec::new();
        for path in paths {
            let name = path.file_name().unwrap();
            let dest = target.join(name);
            std::fs::rename(path, &dest).unwrap();
            moved.push(path.clone());
        }
        (moved, 0, String::new())
    });
    let moved = trash_into(&shelf, &[loose.clone(), pinned.clone()]).unwrap();
    clear_stand_in();
    assert_eq!(moved, 2);
    assert!(!Path::new(&loose).exists());
    assert!(!Path::new(&pinned).exists());
    assert_eq!(shelf.pile(), vec![kept], "both references left, pinned or not");
}

#[test]
fn a_refused_trash_keeps_the_untrashed_reference_and_says_why() {
    let (dir, shelf) = shelf("shelf-trash-refused");
    let kept = dir.file("kept.txt", "z").to_string_lossy().to_string();
    shelf.add(std::slice::from_ref(&kept)).unwrap();
    stand_in(|_paths: &[PathBuf]| (Vec::new(), 1, "Permission denied".to_string()));
    let error = trash_into(&shelf, std::slice::from_ref(&kept)).unwrap_err();
    clear_stand_in();
    assert_eq!(error, "Permission denied");
    assert_eq!(shelf.pile(), vec![kept], "a failed trash leaves the pile alone");
}

#[test]
fn one_file_named_twice_is_trashed_once() {
    let dir = TestDir::new("shelf-trash-twice");
    let file = dir.file("both.txt", "x");
    let text = file.to_string_lossy().to_string();
    let twice = [text.clone(), format!("{text}/"), text];
    assert_eq!(validate_paths(&twice).unwrap(), vec![file]);
}

#[test]
fn a_name_that_is_not_utf8_is_trashed_and_leaves_the_pile() {
    let (dir, shelf) = shelf("shelf-trash-exact");
    let file = dir.path().join(OsStr::from_bytes(b"col\xff"));
    std::fs::write(&file, "x").unwrap();
    let twin = dir.file("col\u{fffd}", "the lossy twin");
    let text = path_text(&file).into_owned();
    shelf.add(&[text.clone(), twin.to_string_lossy().to_string()]).unwrap();
    assert_eq!(shelf.pile()[0], text, "the pile keeps the exact name");
    stand_in(|paths: &[PathBuf]| (paths.to_vec(), 0, String::new()));
    let asked = validate_paths(std::slice::from_ref(&text)).unwrap();
    let moved = trash_into(&shelf, std::slice::from_ref(&text));
    clear_stand_in();
    assert_eq!(asked, vec![file], "the file itself, never the name it looks like");
    assert_eq!(moved, Ok(1));
    assert_eq!(shelf.pile(), vec![twin.to_string_lossy().to_string()]);
    assert!(validate_paths(&[format!("{}/a\0", dir.path().display())]).is_err(), "a forged tail names no file");
}

#[test]
fn a_folder_held_with_a_trailing_slash_leaves_the_pile_with_its_folder() {
    let (dir, shelf) = shelf("shelf-trash-slash");
    let folder = dir.path().join("Projects");
    std::fs::create_dir(&folder).unwrap();
    let held = format!("{}/", folder.display());
    shelf.pin(std::slice::from_ref(&held), true).unwrap();
    assert_eq!(shelf.pile(), vec![held.clone()]);
    stand_in(|paths: &[PathBuf]| (paths.iter().map(|p| p.components().collect()).collect(), 0, String::new()));
    trash_into(&shelf, &[held]).unwrap();
    clear_stand_in();
    assert!(shelf.pile().is_empty());
}

#[test]
fn a_trash_leaves_the_last_move_for_z() {
    let (dir, shelf) = shelf("shelf-trash-undo");
    let file = dir.file("one.txt", "x").to_string_lossy().to_string();
    let moves = crate::shelfundo::Moves::at(dir.path());
    let step = crate::shelfundo::Move { from: "/a".into(), to: "/b".into(), dev: 1, ino: 2, kind: 3, born: None };
    moves.record(std::slice::from_ref(&step), 7).unwrap();
    stand_in(|paths: &[PathBuf]| (paths.to_vec(), 0, String::new()));
    trash_into(&shelf, &[file]).unwrap();
    clear_stand_in();
    assert_eq!(moves.take().unwrap(), vec![step]);
}

// The Trash itself, with its own folder in the sandbox: nothing here stands in for the check that refuses.
struct Trash;
impl Trash {
    fn at(dir: &TestDir) -> Trash {
        crate::backend::hometrash::set_test_trash_root(Some(dir.join("Trash")));
        Trash
    }
}
impl Drop for Trash {
    fn drop(&mut self) {
        crate::backend::hometrash::set_test_trash_root(None);
    }
}

fn ask(rows: &[(&str, &Path)]) -> Vec<String> {
    let pairs = rows.iter().flat_map(|(token, path)| [token.to_string(), path_text(path).into_owned()]);
    std::iter::once(LISTED.to_string()).chain(pairs).collect()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn a_file_replaced_after_it_was_listed_is_refused_and_stays() {
    let (dir, shelf) = shelf("shelf-trash-replaced");
    let _trash = Trash::at(&dir);
    let (file, beside) = (dir.file("report.pdf", "listed"), dir.file("beside.pdf", "listed too"));
    let held = file.to_string_lossy().to_string();
    shelf.add(std::slice::from_ref(&held)).unwrap();
    let (old, other) = (token(&file), token(&beside));
    std::fs::rename(dir.file("newer.pdf", "replacement"), &file).unwrap();
    let error = trash_into(&shelf, &ask(&[(&other, &beside), (&old, &file)])).unwrap_err();
    assert_eq!(error, "report.pdf changed after the shelf listed it, so nothing was moved to the Trash");
    assert_eq!((read(&file).as_str(), read(&beside).as_str()), ("replacement", "listed too"));
    assert_eq!(shelf.pile(), vec![held]);
    let now = token(&file);
    assert_eq!(trash_into(&shelf, &ask(&[(&now, &file)])), Ok(1), "listed again, it is the file that was meant");
    assert!(!file.exists() && shelf.pile().is_empty());
}

#[test]
fn a_parent_link_that_leads_elsewhere_now_is_refused() {
    let (dir, shelf) = shelf("shelf-trash-parent");
    let _trash = Trash::at(&dir);
    let (was, now) = (dir.dir("was"), dir.dir("now"));
    std::fs::write(was.join("a"), "listed").unwrap();
    std::fs::write(now.join("a"), "another").unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&was, &link).unwrap();
    let old = token(&link.join("a"));
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&now, &link).unwrap();
    assert!(trash_into(&shelf, &ask(&[(&old, &link.join("a"))])).is_err());
    assert_eq!((read(&was.join("a")).as_str(), read(&now.join("a")).as_str()), ("listed", "another"));
}

#[test]
fn a_row_with_no_identity_is_refused_and_a_file_that_is_gone_fails_alone() {
    let (dir, shelf) = shelf("shelf-trash-gone");
    let _trash = Trash::at(&dir);
    let (file, gone) = (dir.file("here", "x"), dir.join("gone"));
    for bad in ["none", "", "1:2"] {
        assert!(trash_into(&shelf, &ask(&[(bad, &file)])).is_err(), "{bad} names no file");
        assert!(file.exists());
    }
    let error = trash_into(&shelf, &ask(&[("1:2:3", &gone), (&token(&file), &file)])).unwrap_err();
    assert_eq!(error, "those items are already gone");
    assert!(!file.exists(), "the one that is there still goes");
    assert!(trash_into(&shelf, &[LISTED.to_string(), "/d/a".to_string()]).unwrap_err().contains("identity"));
}

#[test]
fn a_path_named_by_hand_is_trashed_without_an_identity() {
    let (dir, shelf) = shelf("shelf-trash-by-hand");
    let _trash = Trash::at(&dir);
    let file = dir.file("a", "x");
    assert_eq!(trash_into(&shelf, &[path_text(&file).into_owned()]), Ok(1));
    assert!(!file.exists());
}
