use super::*;
use crate::backend::bulkrename;
use crate::backend::renamecompat::{batch::fake, test_before_fallback_link, test_fail_hard_link, test_force_fallback};
use crate::backend::testdir::TestDir;
use std::path::PathBuf;

type Act = Box<dyn FnOnce()>;

thread_local! {
    static AT_LOOK: std::cell::RefCell<Option<(PathBuf, Act)>> = const { std::cell::RefCell::new(None) };
    static FAILED_LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Somebody else's step between a move and the look at the name it went to, or a drive that does not answer this look.
pub(super) fn before_look(path: &Path) -> Result<(), FleaError> {
    if let Some((_, act)) = AT_LOOK.with_borrow_mut(|slot| slot.take_if(|(at, _)| at == path)) {
        act();
    }
    let failing = FAILED_LOOKS.get();
    FAILED_LOOKS.set(failing.saturating_sub(1));
    if failing == 0 { Ok(()) } else { Err(from_io("journal", &path.display().to_string(), &std::io::Error::from_raw_os_error(libc::EIO))) }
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
        if count == at && let Some(act) = act.take() {
            act();
        }
    })
    .unwrap_err();
    assert_eq!(error.where_ == "undo", error.msg.contains("remain") || error.msg.contains("was replaced"), "{}", error.msg);
    (count, error)
}

#[test]
fn an_interrupted_rename_keeps_the_step_by_step_undo() {
    let dir = TestDir::new("undo-staged-partial");
    let mut entry = renamed(&dir, &["b", "a", "d", "c"]);
    assert!(handles(&entry, ""));
    let device = crate::backend::mountinfo::dev_majmin(std::os::unix::fs::MetadataExt::dev(&dir.path().metadata().unwrap()));
    for (fstype, ours) in [("nfs4", true), ("fuseblk", true), ("fuse.sshfs", false), ("fuse.mergerfs", false), ("fuse.rclone", false)] {
        let mounts = format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {device} / {} rw - {fstype} nas:/ rw\n", dir.path().display());
        assert_eq!(handles(&entry, &mounts), ours, "{fstype}");
    }
    // One file was moved to a FUSE drive since, which changes only what the entry holds of it after the rename.
    let [now, proc] = [dir.path().join("a"), "/proc".into()].map(|path| look(&path, "").unwrap());
    entry.rebase(&now, &proc);
    assert!(handles(&entry, &format!("1 0 {} / / rw - fuse.sshfs nas:/ rw\n", crate::backend::mountinfo::dev_majmin(proc.parts().0))));
    entry.steps.truncate(4);
    assert!(!handles(&entry, ""), "four files are still under temporary names");
    assert!(!handles(&renamed(&TestDir::new("undo-staged-plain"), &["x", "y"]), ""), "no temporary names");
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

// The first look comes right after a file got a hidden name.
#[test]
fn one_failed_look_leaves_no_file_hidden_and_two_name_the_place() {
    for (failing, left) in [(1, 0), (2, 1)] {
        let dir = TestDir::new("undo-staged-eio");
        let entry = renamed(&dir, &["b", "a"]);
        std::fs::write(dir.path().join("a"), "edited b").unwrap();
        FAILED_LOOKS.set(failing);
        let done = run(&entry, "", &mut |_, _| {});
        assert_eq!((FAILED_LOOKS.get(), hidden(&dir)), (0, left));
        match done {
            Ok(()) => assert_eq!(["a", "b"].map(|name| text(&dir.path().join(name))), ["a", "edited b"]),
            Err(error) => assert!(left == 1 && staged(&entry).iter().any(|place| place.exists() && error.msg.contains(&place.display().to_string())), "{}", error.msg),
        }
    }
}

// A share of a mergerfs folder says nfs4, but its numbers come from the path too.
#[test]
fn a_new_number_under_the_hidden_name_keeps_the_step_by_step_undo() {
    let dir = TestDir::new("undo-staged-numbers");
    let mut entry = renamed(&dir, &["b", "a"]);
    let Step::Moved { after, .. } = &mut entry.steps[0] else { panic!("only moves") };
    let (dev, ino, kind, len, mtime, ctime, born) = after.to_parts();
    *after = ItemIdentity::from_parts(dev, ino + 1, kind, len, mtime, ctime, born);
    assert!(!handles(&entry, ""));
}

// The Undo of a move to another drive brings a file back as a new one and writes its number into the older steps that had it last.
#[test]
fn a_file_that_was_on_another_drive_since_leaves_nothing_hidden() {
    for gone in [false, true] {
        let dir = TestDir::new("undo-staged-returned");
        let mut entry = renamed(&dir, &["b", "a"]);
        let [a, b, new] = ["a", "b", "new"].map(|name| dir.path().join(name));
        let was = look(&a, "").unwrap();
        std::fs::copy(&a, &new).unwrap();
        std::fs::rename(&new, &a).unwrap();
        entry.rebase(&was, &look(&a, "").unwrap());
        assert!(handles(&entry, "") && (!gone || std::fs::rename(&b, dir.path().join("away")).is_ok()));
        run(&entry, "", &mut |_, _| {}).unwrap_err();
        assert_eq!(hidden(&dir), 0, "{gone}");
        let kept = ["a", "b", "away"].map(|name| std::fs::read_to_string(dir.path().join(name)).ok());
        let want = if gone { [Some("b"), None, Some("a")] } else { [Some("a"), Some("b"), None] };
        assert_eq!(kept.each_ref().map(Option::as_deref), want);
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
