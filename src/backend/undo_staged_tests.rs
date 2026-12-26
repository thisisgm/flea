use super::*;
use crate::backend::bulkrename;
use crate::backend::renamecompat::{batch::fake, test_before_fallback_link, test_fail_hard_link, test_force_fallback};
use crate::backend::testdir::TestDir;
use std::path::PathBuf;

type Act = Box<dyn FnOnce()>;

thread_local! {
    static AT_LOOK: std::cell::RefCell<Option<(PathBuf, Act)>> = const { std::cell::RefCell::new(None) };
    static NUMBERS_BY_PATH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Somebody else's step between a move and the look at the name it went to.
pub(super) fn before_look(path: &Path) {
    if let Some((_, act)) = AT_LOOK.with_borrow_mut(|slot| slot.take_if(|(at, _)| at == path)) {
        act();
    }
}

// mergerfs makes the inode number of a folder from its path.
pub(super) fn numbered(path: &Path, item: ItemIdentity) -> ItemIdentity {
    if !NUMBERS_BY_PATH.get() || !item.is_dir() {
        return item;
    }
    let (dev, _, kind, len, mtime, changed, born) = item.to_parts();
    let number = path.as_os_str().as_encoded_bytes().iter().fold(7, |sum: u64, byte| sum.wrapping_mul(31) + u64::from(*byte));
    ItemIdentity::from_parts(dev, number, kind, len, mtime, changed, born)
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

// Files named a, b, c, ... that hold their own first name, renamed in one go.
fn renamed(dir: &TestDir, names: &[&str]) -> Entry {
    let first = ["a", "b", "c", "d"];
    bulk(first[..names.len()].iter().map(|n| dir.file(n, n).display().to_string()).collect(), names)
}

fn bulk(paths: Vec<String>, names: &[&str]) -> Entry {
    let names = names.iter().map(|n| n.to_string()).collect();
    let (steps, result) = bulkrename::bulk_work_for_test(paths, names);
    result.unwrap();
    Entry { op: "bulkrename".into(), steps }
}

fn staged(entry: &Entry) -> Vec<PathBuf> {
    let to = |step: &Step| match step {
        Step::Moved { to, .. } => to.clone(),
        _ => panic!("only moves"),
    };
    entry.steps.iter().map(to).filter(|path| temporary(path)).collect()
}

fn hidden(dir: &TestDir) -> usize {
    std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|item| temporary(&item.as_ref().unwrap().path()))
        .count()
}

// Runs the Undo and calls act once, right after the move with this number.
fn undo_with(entry: &Entry, at: usize, act: impl FnOnce()) -> (usize, FleaError) {
    let (mut count, mut act) = (0, Some(act));
    let error = run(entry, "", &mut |_, _| {
        count += 1;
        if count == at
            && let Some(act) = act.take()
        {
            act();
        }
    })
    .unwrap_err();
    (count, error)
}

#[test]
fn an_interrupted_rename_keeps_the_step_by_step_undo() {
    let dir = TestDir::new("undo-staged-partial");
    let mut entry = renamed(&dir, &["b", "a", "d", "c"]);
    assert!(handles(&entry, ""));
    let device = crate::backend::mountinfo::dev_majmin(std::os::unix::fs::MetadataExt::dev(&dir.path().metadata().unwrap()));
    for (fstype, ours) in [("nfs4", true), ("fuse.sshfs", false)] {
        let mounts = format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {device} / {} rw - {fstype} nas:/ rw\n", dir.path().display());
        assert_eq!(handles(&entry, &mounts), ours, "{fstype}");
    }
    entry.steps.truncate(4);
    assert!(!handles(&entry, ""), "four files are still under temporary names");
    let plain = TestDir::new("undo-staged-plain");
    assert!(!handles(&renamed(&plain, &["x", "y"]), ""), "no temporary names");
}

#[test]
fn bulk_undo_refuses_missing_or_replaced_source_before_moving_anything() {
    for replace in [false, true] {
        let dir = TestDir::new("undo-staged-first");
        let entry = renamed(&dir, &["b", "a"]);
        std::fs::rename(dir.path().join("b"), dir.path().join("away")).unwrap();
        if replace {
            dir.file("b", "theirs");
        }
        let (moves, error) = undo_with(&entry, 0, || {});
        assert_eq!((moves, hidden(&dir)), (0, 0));
        assert_eq!(text(&dir.path().join("a")), "b");
        assert_eq!(error.path, dir.path().join("b").display().to_string());
    }
}

#[test]
fn a_put_back_never_replaces_a_file_that_took_the_name() {
    let dir = TestDir::new("undo-staged-taken");
    let entry = renamed(&dir, &["b", "a"]);
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let (new, away) = (a.clone(), dir.path().join("away"));
    let (_, error) = undo_with(&entry, 1, || {
        std::fs::rename(&b, &away).unwrap();
        test_force_fallback(true);
        test_fail_hard_link(Some(libc::EOPNOTSUPP));
        test_before_fallback_link(Some(Box::new(move || std::fs::write(new, "theirs").unwrap())));
    });
    test_force_fallback(false);
    test_fail_hard_link(None);
    test_before_fallback_link(None);
    if a.exists() {
        assert_eq!(text(&a), "theirs");
    }
    // Its old name is free, so the file goes there. This drive has no exclusive rename, so the hidden name stays beside it.
    assert_eq!((text(&away), text(&dir.path().join("b")), hidden(&dir)), ("a".into(), "b".into(), 1));
    assert!(!error.msg.contains("staged files"), "{}", error.msg);
}

#[test]
fn a_put_back_leaves_a_file_that_somebody_else_put_there() {
    let dir = TestDir::new("undo-staged-theirs");
    let entry = renamed(&dir, &["b", "a"]);
    let places = staged(&entry);
    std::fs::write(&places[0], "in the way").unwrap();
    let saved = dir.path().join("saved");
    let (_, error) = undo_with(&entry, 1, || {
        std::fs::rename(&places[1], &saved).unwrap();
        std::fs::write(&places[1], "theirs").unwrap();
    });
    assert_eq!((text(&places[1]), text(&saved)), ("theirs".into(), "b".into()));
    assert!(!dir.path().join("a").exists());
    assert!(error.msg.contains(&places[1].display().to_string()), "{}", error.msg);
}

// A server can show the old item until the move, so somebody else's file may be what landed. It goes back to its own name.
#[test]
fn an_item_that_landed_as_another_one_goes_back() {
    let dir = TestDir::new("undo-staged-landed");
    let place = dir.file(&format!("{TEMP_PREFIX}1-0-1"), "theirs");
    let (shown, old) = (dir.path().join("a"), dir.path().join("b"));
    let item = Parked { home: &shown, old: Some(&old), seen: Some(look(&place, "").unwrap()) };
    let parked = BTreeMap::from([(place.as_path(), item)]);
    let mut twins = Vec::new();
    let left = show_all(&RenameBatch::keeping_old_names(), parked, "", &mut twins, &mut |_, _| {});
    assert!(left.is_empty() && twins.is_empty() && !place.exists() && !old.exists());
    assert_eq!(text(&shown), "theirs");
}

// a, b, c became b, c, x. One old name is taken again while its file waits under a temporary name.
#[test]
fn a_late_failure_never_moves_a_visible_file() {
    // The file of c goes back to x. The file of b would have to go to c, which has its own file again, so it stays and is named.
    let cases = [("c", ["a", "b", "theirs", "c"], 0), ("b", ["a", "theirs", "c", ""], 1)];
    for (taken, left, waits) in cases {
        let dir = TestDir::new("undo-staged-late");
        let entry = renamed(&dir, &["b", "c", "x"]);
        let taken = dir.path().join(taken);
        let (_, error) = undo_with(&entry, 3, || std::fs::write(&taken, "theirs").unwrap());
        assert_eq!(error.path, taken.display().to_string());
        let now = ["a", "b", "c", "x"]
            .map(|name| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default());
        assert_eq!((now.each_ref().map(String::as_str), hidden(&dir)), (left, waits), "{}", error.msg);
        let place = &staged(&entry)[0];
        assert_eq!(error.msg.contains(&place.display().to_string()), waits == 1, "{}", error.msg);
    }
}

// On a mount without hard links the look at a name and the rename are two steps, and somebody takes the name in between.
#[test]
fn after_a_failure_no_name_is_taken_that_could_be_somebody_elses() {
    let dir = TestDir::new("undo-staged-linkless");
    let entry = renamed(&dir, &["b", "a"]);
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let server = fake::serve(Some(libc::EOPNOTSUPP), 0, false);
    server.0.take_late(&a);
    let (_, error) = undo_with(&entry, 2, || std::fs::write(&b, "theirs").unwrap());
    drop(server);
    assert_eq!(text(&b), "theirs");
    assert!(!a.exists() || text(&a) == "other");
    assert_eq!(hidden(&dir), 2);
    for place in staged(&entry) {
        assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
    }
}

// A folder may replace an empty folder, and this mount cannot refuse that. So after a failure both folders wait, and the message names them.
#[test]
fn a_folder_stays_hidden_where_the_mount_cannot_refuse_a_taken_name() {
    let dir = TestDir::new("undo-staged-folder");
    let [a, b] = ["a", "b"].map(|name| dir.dir(name));
    dir.file("a/in", "a");
    dir.file("b/in", "b");
    let entry = bulk([&a, &b].map(|path| path.display().to_string()).to_vec(), &["b", "a"]);
    let _server = fake::serve(Some(libc::EOPNOTSUPP), 0, false);
    let mut theirs = None;
    let (_, error) = undo_with(&entry, 2, || {
        std::fs::create_dir(&b).unwrap();
        theirs = Some(look(&b, "").unwrap());
    });
    assert_eq!(error.path, b.display().to_string());
    assert!(theirs.unwrap().same_item(&look(&b, "").unwrap()) && !a.exists());
    let places = staged(&entry);
    assert_eq!((text(&places[0].join("in")), text(&places[1].join("in"))), ("a".into(), "b".into()));
    for place in places {
        assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
    }
}

// a, b, c became b, a, x. The first move gives c its old name, and somebody saves a newer c. Then the Undo fails, and nobody's visible file moves.
#[test]
fn a_newer_file_under_an_old_name_stays() {
    for before_the_look in [true, false] {
        let dir = TestDir::new("undo-staged-newer");
        let entry = renamed(&dir, &["b", "a", "x"]);
        let [a, c, away, kept] = ["a", "c", "away", "kept"].map(|name| dir.path().join(name));
        let (saved, gone) = (c.clone(), a.clone());
        let act = move || {
            std::fs::rename(&saved, &kept).unwrap();
            std::fs::write(&saved, "newer").unwrap();
            std::fs::rename(&gone, &away).unwrap();
        };
        let (_, error) = if before_the_look {
            AT_LOOK.set(Some((c.clone(), Box::new(act))));
            undo_with(&entry, 0, || {})
        } else {
            undo_with(&entry, 1, act)
        };
        assert_eq!(error.path, a.display().to_string());
        let now = ["a", "b", "c", "x", "kept"].map(|n| std::fs::read_to_string(dir.path().join(n)).ok());
        let want = [None, Some("a"), Some("newer"), None, Some("c")];
        assert_eq!((now.each_ref().map(Option::as_deref), hidden(&dir)), (want, 0));
    }
}

// A swap, a chain and a swap beside a plain rename of folders on mergerfs, undone, and stopped after the move with this number.
#[test]
fn a_folder_with_a_new_number_for_each_name_is_still_the_same_folder() {
    for (names, at, straight) in [(["b", "a", "c"], 2, None), (["b", "c", "x"], 2, Some("a")), (["b", "a", "x"], 3, Some("c"))] {
        for stopped in [false, true] {
            let dir = TestDir::new("undo-staged-numbers");
            let first = ["a", "b", "c"].map(|name| {
                let folder = dir.dir(name);
                std::fs::write(folder.join("in"), name).unwrap();
                folder
            });
            let mut entry = bulk(first.iter().map(|path| path.display().to_string()).collect(), &names);
            NUMBERS_BY_PATH.set(true);
            for step in &mut entry.steps {
                if let Step::Moved { from, to, before, after, .. } = step {
                    *before = numbered(from, before.clone());
                    *after = numbered(to, after.clone());
                }
            }
            if stopped {
                let last = staged(&entry)[0].clone();
                let away = dir.path().join("away");
                let (_, error) = undo_with(&entry, at, || std::fs::rename(&last, &away).unwrap());
                assert!(!error.msg.contains("was replaced"), "{names:?} {}", error.msg);
            } else {
                let mut told = Vec::new();
                run(&entry, "", &mut |_, now| told.push(now)).unwrap();
                assert_eq!(first.each_ref().map(|path| text(&path.join("in"))), ["a", "b", "c"]);
                // Older steps in the Undo history learn the number of a folder that never had a hidden name.
                if let Some(name) = straight {
                    let now = look(&dir.path().join(name), "").unwrap();
                    assert!(told.iter().any(|told| told.same_item(&now)), "{names:?} {name}");
                }
            }
            NUMBERS_BY_PATH.set(false);
            assert_eq!(hidden(&dir), 0, "{names:?} {stopped}");
        }
    }
}

// Somebody else's file arrives under the hidden name, and its own name is taken by then. It waits there and never gets the old name of ours.
#[test]
fn a_file_swapped_in_never_takes_the_old_name_of_another() {
    // The renamed files, their new names, the name the file came from, and what the Undo leaves in a and b.
    let swap = (["a", "b"], ["b", "a"], "b", ["b", "newer"]);
    let chain = (["b", "a"], ["c", "b"], "c", ["a", ""]);
    for (paths, names, home, left) in [swap, chain] {
        let dir = TestDir::new("undo-staged-foreign");
        let entry = bulk(paths.map(|n| dir.file(n, n).display().to_string()).to_vec(), &names);
        let place = staged(&entry)[0].clone();
        let [home, saved] = [home, "saved"].map(|name| dir.path().join(name));
        let (theirs, taken) = (place.clone(), home.clone());
        let act = move || {
            std::fs::rename(&theirs, saved).unwrap();
            std::fs::write(&theirs, "theirs").unwrap();
            std::fs::write(&taken, "newer").unwrap();
        };
        AT_LOOK.set(Some((place.clone(), Box::new(act))));
        let (_, error) = undo_with(&entry, 0, || {});
        let now = ["a", "b"].map(|name| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default());
        assert_eq!((now.each_ref().map(String::as_str), text(&home)), (left, "newer".into()), "{}", error.msg);
        assert_eq!((text(&place), hidden(&dir)), ("theirs".into(), 1));
        assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
    }
}

// The file that arrived under the hidden name is not the one that left, so it goes back where it came from.
#[test]
fn a_file_swapped_in_during_a_move_goes_back() {
    let dir = TestDir::new("undo-staged-swapped");
    let entry = renamed(&dir, &["b", "a"]);
    let (place, saved) = (staged(&entry)[1].clone(), dir.path().join("saved"));
    let theirs = place.clone();
    let act = move || {
        std::fs::rename(&theirs, saved).unwrap();
        std::fs::write(&theirs, "theirs").unwrap();
    };
    AT_LOOK.set(Some((place, Box::new(act))));
    let (_, error) = undo_with(&entry, 0, || {});
    assert!(error.msg.contains("was replaced"), "{}", error.msg);
    let now = ["a", "b", "saved"].map(|name| text(&dir.path().join(name)));
    assert_eq!((now, hidden(&dir)), (["theirs", "a", "b"].map(String::from), 0));
}

#[test]
fn one_lost_file_does_not_keep_the_others_from_their_old_names() {
    let dir = TestDir::new("undo-staged-rest");
    let entry = renamed(&dir, &["b", "a", "d", "c"]);
    let lost = staged(&entry)[3].clone();
    let (_, error) = undo_with(&entry, 4, || std::fs::rename(&lost, dir.path().join("lost")).unwrap());
    assert_eq!(error.path, lost.display().to_string());
    let now = ["a", "b", "c", "lost"].map(|name| text(&dir.path().join(name)));
    assert_eq!((now, hidden(&dir)), (["a", "b", "c", "d"].map(String::from), 0));
}

// With two names for three files one of them has to wait, and the message says where it is.
#[test]
fn a_file_without_a_free_name_is_named() {
    let dir = TestDir::new("undo-staged-full");
    let entry = renamed(&dir, &["b", "a"]);
    let a = dir.path().join("a");
    let (_, error) = undo_with(&entry, 2, || std::fs::write(&a, "theirs").unwrap());
    assert_eq!((text(&a), text(&dir.path().join("b"))), ("theirs".into(), "b".into()));
    let place = &staged(&entry)[0];
    assert_eq!((text(place), hidden(&dir)), ("a".into(), 1));
    assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
}

// Another program can put its own file under a hidden name at any moment. So on a server without an exclusive rename the way back deletes nothing.
#[test]
fn the_way_back_leaves_the_hidden_name_as_a_second_one() {
    let dir = TestDir::new("undo-staged-twin");
    let server = fake::serve(None, 0, false);
    let entry = renamed(&dir, &["b", "a"]);
    let [a, b] = ["a", "b"].map(|name| dir.path().join(name));
    let places = staged(&entry);
    std::fs::write(&places[0], "in the way").unwrap();
    let mut told = Vec::new();
    let error = run(&entry, "", &mut |_, now| told.push(now)).unwrap_err();
    // Older steps in the Undo history learn how the file looks with its second name.
    assert!(told.last().unwrap().unchanged_for_move(&look(&a, "").unwrap()));
    assert!(error.msg.contains(&places[0].display().to_string()), "{}", error.msg);
    assert_eq!([&a, &b, &places[0], &places[1]].map(|path| text(path)), ["b", "a", "in the way", "b"]);
    assert!(look(&a, "").unwrap().same_item(&look(&places[1], "").unwrap()));
    let twin = format!("not copies: {} (of {})", places[1].display(), a.display());
    assert!(error.msg.ends_with(&twin) && !error.msg.contains("staged files"), "{}", error.msg);

    // The names that are left are in nobody's way: the next swap and its Undo work.
    let next = bulk([&a, &b].map(|path| path.display().to_string()).to_vec(), &["b", "a"]);
    run(&next, "", &mut |_, _| {}).unwrap();
    drop(server);
    assert_eq!([&a, &b, &places[0], &places[1]].map(|path| text(path)), ["b", "a", "in the way", "b"]);
    assert_eq!(hidden(&dir), 2);
}

#[test]
fn files_that_reach_their_old_names_after_a_failure_keep_the_hidden_one_too() {
    let dir = TestDir::new("undo-staged-twins");
    let server = fake::serve(None, 0, false);
    let entry = renamed(&dir, &["b", "a", "d", "c"]);
    let lost = staged(&entry)[3].clone();
    let (_, error) = undo_with(&entry, 4, || std::fs::rename(&lost, dir.path().join("lost")).unwrap());
    drop(server);
    let now = ["a", "b", "c", "lost"].map(|name| text(&dir.path().join(name)));
    assert_eq!((now, hidden(&dir)), (["a", "b", "c", "d"].map(String::from), 3));
    for (place, name) in staged(&entry).iter().zip(["a", "b", "c"]) {
        assert!(error.msg.contains(&format!("{} (of {})", place.display(), dir.path().join(name).display())), "{}", error.msg);
    }
}
