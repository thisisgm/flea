//! One leaf taken back: the item asked about goes, and whatever else holds its name stays.
use super::*;
use crate::backend::opsreq::destdir::test_hook;
use crate::backend::renamecompat::{test_fail_renameat2, EINVAL, ENOSYS, EOPNOTSUPP};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_item_that_was_made_is_removed_and_leaves_no_claim_behind() {
    let d = TestDir::new("leafclaim-ours");
    let dir = d.dir("in");
    let path = d.file("in/a", "made");
    let made = ItemIdentity::inspect(&path).unwrap();
    d.assert_contains(&path);
    remove(&path, |there| made.unedited(there)).unwrap();
    assert!(names(&dir).is_empty());
    assert!(
        matches!(remove(&path, |_| true), Err(Refused::Io(e)) if e.kind() == ErrorKind::NotFound)
    );
}

#[test]
fn another_item_at_the_name_goes_back_whole() {
    for folder in [false, true] {
        let d = TestDir::new("leafclaim-foreign");
        let (dir, path) = (d.dir("in"), d.join("in/a"));
        if folder {
            d.dir("in/a");
            d.file("in/a/inside", "theirs");
        } else {
            d.file("in/a", "theirs");
        }
        let before = ItemIdentity::inspect(&path).unwrap();
        assert!(matches!(remove(&path, |_| false), Err(Refused::Replaced)));
        assert_eq!(names(&dir), ["a"]);
        assert!(before.same_item(&ItemIdentity::inspect(&path).unwrap()));
    }
}

#[track_caller]
fn kept_at<T: std::fmt::Debug>(refused: Result<T, Refused>) -> PathBuf {
    match refused {
        Err(Refused::Kept(Retained(privatedir::Kept(Some(path)), _))) => path,
        other => panic!("{other:?}"),
    }
}

// The name is taken a second time while the first foreign item is claimed, so neither may be overwritten.
#[test]
fn an_item_that_cannot_go_back_is_kept_beside_and_named() {
    let d = TestDir::new("leafclaim-kept");
    let dir = d.dir("in");
    let path = d.file("in/a", "first");
    let again = path.clone();
    let refused = remove(&path, |_| {
        std::fs::write(&again, "second").unwrap();
        false
    });
    let kept = kept_at(refused);
    assert_eq!(kept, private_in(&dir).join("a"));
    assert_eq!(names(&dir).len(), 2, "the private folder and the new item");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
}

// The private folder is renamed too, and its old name now holds someone else's item: the path given is where the claim went.
#[test]
fn an_item_kept_in_a_folder_that_was_moved_is_named_where_it_is_now() {
    let d = TestDir::new("leafclaim-kept-moved");
    let dir = d.dir("in");
    let path = d.file("in/a", "first");
    let aside = d.join("aside");
    let refused = remove(&path, |_| {
        let at = private_in(&dir);
        std::fs::rename(&at, &aside).unwrap();
        std::fs::create_dir(&at).unwrap();
        std::fs::write(at.join("a"), "decoy").unwrap();
        std::fs::write(&path, "second").unwrap();
        false
    });
    let kept = kept_at(refused);
    assert_eq!(kept, aside.join("a"));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
}

#[test]
fn a_foreign_item_returns_to_its_own_folder_when_that_folder_is_renamed() {
    let d = TestDir::new("leafclaim-moved");
    let (dir, moved) = (d.dir("in"), d.join("moved"));
    let path = d.file("in/a", "theirs");
    let swap = (dir.clone(), moved.clone());
    test_hook::after_check(&path, 1, move || {
        std::fs::rename(&swap.0, &swap.1).unwrap();
        std::fs::create_dir(&swap.0).unwrap();
    });
    assert!(matches!(remove(&path, |_| false), Err(Refused::Replaced)));
    assert!(names(&dir).is_empty());
    assert_eq!(names(&moved), ["a"]);
}

// The one private folder a claim made in `dir`.
fn private_in(dir: &Path) -> PathBuf {
    let found: Vec<String> = names(dir)
        .into_iter()
        .filter(|name| name.starts_with(".flea-private-"))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    dir.join(&found[0])
}

// The item was judged, and everything the shared folder shows is given to someone else before it is removed.
#[test]
fn a_swap_of_the_claim_s_name_after_the_check_reaches_nothing() {
    let d = TestDir::new("leafclaim-private");
    let dir = d.dir("in");
    let path = d.file("in/a", "made");
    let made = ItemIdentity::inspect(&path).unwrap();
    let aside = d.join("aside");
    let mut private = PathBuf::new();
    let seen = std::cell::RefCell::new(&mut private);
    remove(&path, |there| {
        let at = private_in(&dir);
        let mode = at.symlink_metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "the claim is closed to others");
        assert_eq!(names(&dir).len(), 1, "no claim shows in the shared folder");
        std::fs::rename(&at, &aside).unwrap();
        std::fs::create_dir(&at).unwrap();
        std::fs::write(at.join("a"), "sentinel").unwrap();
        std::fs::write(&path, "second").unwrap();
        **seen.borrow_mut() = at;
        made.unedited(there)
    })
    .unwrap();
    assert!(names(&aside).is_empty(), "the claimed item itself went");
    assert_eq!(
        std::fs::read_to_string(private.join("a")).unwrap(),
        "sentinel"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
}

// The other name is there when the claim is judged and goes right after, so the claimed one is the last and goes back.
#[test]
fn an_item_whose_other_name_goes_after_the_check_goes_back() {
    let d = TestDir::new("leafclaim-last");
    let (dir, path) = (d.dir("in"), d.file("in/a", "made"));
    let other = d.join("other");
    std::fs::hard_link(&path, &other).unwrap();
    d.assert_contains(&other);
    let refused = remove(&path, |_| std::fs::remove_file(&other).is_ok());
    assert!(matches!(refused, Err(Refused::Replaced)), "{refused:?}");
    assert_eq!(names(&dir), ["a"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "made");
}

// With no atomic rename a plain one could land on a new arrival, so nothing goes back and the item is named.
#[test]
fn a_restore_without_the_atomic_rename_keeps_the_item_and_overwrites_nothing() {
    for code in [EINVAL, EOPNOTSUPP, ENOSYS] {
        for arrives in [true, false] {
            let d = TestDir::new("leafclaim-noflag");
            let (dir, path) = (d.dir("in"), d.join("in/a"));
            symlink("theirs", &path).unwrap();
            let refused = remove(&path, |_| {
                if arrives {
                    std::fs::write(&path, "sentinel").unwrap();
                }
                test_fail_renameat2(code);
                false
            });
            let kept = kept_at(refused);
            assert_eq!(std::fs::read_link(&kept).unwrap(), Path::new("theirs"));
            assert_eq!(kept, private_in(&dir).join("a"), "{code} {arrives}");
            let there = std::fs::read_to_string(&path).ok();
            assert_eq!(there.as_deref(), arrives.then_some("sentinel"));
        }
    }
}

#[test]
fn a_claim_without_the_atomic_rename_is_refused_and_moves_nothing() {
    let d = TestDir::new("leafclaim-refused");
    let dir = d.dir("in");
    let path = d.file("in/a", "made");
    test_fail_renameat2(EOPNOTSUPP);
    assert!(
        matches!(remove(&path, |_| true), Err(Refused::Io(e)) if e.kind() == ErrorKind::Unsupported)
    );
    assert_eq!(names(&dir), ["a"]);
}
