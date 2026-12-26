// Whole batches on an NFS folder, from the plan to Undo, with every step of the workers noted.
use super::*;
use crate::backend::renamecompat::batch::fake::{nfs, serve, undo, Held, Kind};
use crate::backend::renamecompat::EPERM;
use std::os::unix::ffi::OsStrExt;

const EMLINK: i32 = 31;

fn numbered(directory: &TestDir, count: usize) -> (Vec<PathBuf>, Vec<String>) {
    let paths = (0..count).map(|n| directory.file(&format!("old{n:02}"), &n.to_string())).collect();
    (paths, (0..count).map(|n| format!("new{n:02}")).collect())
}

fn folders_at(paths: &[PathBuf]) {
    for path in paths {
        std::fs::remove_file(path).unwrap();
        std::fs::create_dir(path).unwrap();
    }
}

fn planned(paths: &[PathBuf], new_names: &[String]) -> Vec<Item> {
    let paths: Vec<String> = paths.iter().map(|path| flea::bytename::path_text(path).into_owned()).collect();
    plan(&paths, new_names).unwrap().0
}

fn landed_names(steps: &[Step]) -> Vec<String> {
    let name = |step: &Step| match step {
        Step::Moved { to, .. } => to.file_name().unwrap().to_string_lossy().into_owned(),
        other => panic!("expected a Moved step: {other:?}"),
    };
    steps.iter().map(name).collect()
}

fn asked(held: &Held) -> [usize; 4] {
    [Kind::Flag, Kind::Link, Kind::Probe, Kind::Plain].map(|kind| held.0.count(kind))
}

#[test]
fn a_batch_asks_for_the_flag_once_and_never_mixes_the_link_and_unlink_of_two_files() {
    let directory = TestDir::new("server-many");
    let (paths, new_names) = numbered(&directory, 20);
    let _mount = nfs(&directory);
    let held = serve(None, 8, false);
    let (steps, result) = execute(planned(&paths, &new_names));
    assert_eq!((result.unwrap(), landed_names(&steps)), (20, new_names.clone()));
    assert_eq!((asked(&held), held.0.most_asks(), held.0.most_pairs()), ([1, 20, 0, 0], 8, 1));
    drop(held);
    assert!((0..20).all(|n| std::fs::read_to_string(directory.join(&new_names[n])).unwrap() == n.to_string()));
    undo(steps);
    assert!((0..20).all(|n| std::fs::read_to_string(&paths[n]).unwrap() == n.to_string()));
}

#[test]
fn what_needs_a_look_before_the_rename_never_overlaps() {
    // Folders, a volume without links, and a file that has every link it may have.
    for (label, link, folders, want) in [
        ("folders", None, true, [1, 0, 0, 12]),
        ("linkless", Some(EPERM), false, [1, 12, 13, 12]),
        ("full", Some(EMLINK), false, [1, 12, 0, 12]),
    ] {
        let directory = TestDir::new("server-plain");
        let (paths, new_names) = numbered(&directory, 12);
        if folders {
            folders_at(&paths);
        }
        let _mount = nfs(&directory);
        let held = serve(link, 0, false);
        let (steps, result) = execute(planned(&paths, &new_names));
        assert_eq!((result.unwrap(), landed_names(&steps)), (12, new_names.clone()), "{label}");
        assert_eq!((asked(&held), held.0.most_plains()), (want, 1), "{label}");
        assert_eq!(held.0.names(Kind::Plain), new_names, "{label}: one after another, in the order of the batch");
        drop(held);
        undo(steps);
        assert!(paths.iter().all(|path| path.symlink_metadata().is_ok()), "{label}");
    }
}

#[test]
fn new_names_a_server_takes_for_one_go_one_after_another() {
    for pair in [["Foo", "FOO"], ["caf\u{e9}", "cafe\u{301}"], ["OLD01", "x"]] {
        for (link, folders) in [(None, false), (Some(EPERM), false), (None, true)] {
            let directory = TestDir::new("server-twins");
            // Ten more, so that workers would have enough to do.
            let (paths, mut new_names) = numbered(&directory, 12);
            new_names.splice(4..6, names(&pair));
            if folders {
                folders_at(&paths);
            }
            let _mount = nfs(&directory);
            let held = serve(link, 0, false);
            let (steps, result) = execute(planned(&paths, &new_names));
            assert_eq!((result.unwrap(), landed_names(&steps)), (12, new_names));
            assert!(!held.0.helped() && held.0.most_plains() < 2, "{pair:?} {link:?} folders: {folders}");
        }
    }
}

#[test]
fn names_that_are_not_utf8_go_one_after_another_and_stay_apart() {
    let directory = TestDir::new("server-raw");
    let (mut paths, new_names) = numbered(&directory, 12);
    for (n, name) in [(4, &b"col\xff"[..]), (5, b"col\xfe")] {
        let raw = directory.path().join(std::ffi::OsStr::from_bytes(name));
        std::fs::rename(&paths[n], &raw).unwrap();
        paths[n] = raw;
    }
    let _mount = nfs(&directory);
    let held = serve(None, 0, false);
    let (steps, result) = execute(planned(&paths, &new_names));
    assert_eq!((result.unwrap(), held.0.helped()), (12, false));
    drop(held);
    assert!((0..12).all(|n| std::fs::read_to_string(directory.join(&new_names[n])).unwrap() == n.to_string()));
    undo(steps);
    assert!((0..12).all(|n| std::fs::read_to_string(&paths[n]).unwrap() == n.to_string()));
}

#[test]
fn one_source_with_two_spellings_leaves_no_unjournaled_destination() {
    for alias in ["FOO", "server-alias"] {
        let directory = TestDir::new("server-source-alias");
        let work = directory.dir("work");
        let seed = directory.file("work/seed", "seed");
        let canonical = directory.file("work/Foo", "payload");
        let alternate = work.join(alias);
        let _mount = nfs(&directory);
        let held = serve(None, 0, false);
        held.0.alias(alternate.clone(), canonical.clone());
        let contents = || {
            let mut files: Vec<_> = std::fs::read_dir(&work).unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    (entry.file_name().into_string().unwrap(), std::fs::read_to_string(entry.path()).unwrap())
                })
                .collect();
            files.sort();
            files
        };
        let before = contents();
        let items = planned(&[seed, canonical, alternate], &names(&["s", "x", "y"]));
        assert!(!distinct_sources(&items), "{alias} shares an inode");
        let (steps, result) = execute(items);
        assert!(result.is_err(), "{alias}");
        assert_eq!(landed_names(&steps), names(&["s", "x"]));
        assert_eq!(contents(), vec![("s".into(), "seed".into()), ("x".into(), "payload".into())]);
        assert!(!held.0.helped(), "{alias}");
        drop(held);
        undo(steps);
        assert_eq!(contents(), before, "{alias}");
    }
}

#[test]
fn what_the_workers_landed_before_an_error_comes_back_with_one_undo() {
    let directory = TestDir::new("server-partial");
    let (paths, new_names) = numbered(&directory, 40);
    // A folder waits for the workers to end, and after an error it is not renamed at all.
    folders_at(&paths[3..4]);
    let items = planned(&paths, &new_names);
    // Another program takes a name after the plan has looked at it.
    let taken = directory.file("new05", "theirs");
    let _mount = nfs(&directory);
    let held = serve(None, 8, false);
    let (steps, result) = execute(items);
    let error = result.expect_err("the taken name fails");
    assert_eq!((error.where_.as_str(), error.path.as_str()), ("bulkrename", &*taken.to_string_lossy()));
    assert_eq!((held.0.most_asks(), held.0.count(Kind::Plain)), (8, 0));
    drop(held);
    let landed = landed_names(&steps);
    // The seven that ran beside the refused one have ended and are kept, in the order of the batch.
    let beside: Vec<String> = [0, 1, 2, 4, 6, 7, 8, 9].map(|n: usize| new_names[n].clone()).into();
    assert!(landed.starts_with(&beside) && landed.is_sorted(), "{landed:?}");
    let as_landed = |landed: &[String]| {
        for (n, path) in paths.iter().enumerate() {
            let gone = landed.contains(&new_names[n]);
            assert_eq!(path.symlink_metadata().is_err(), gone, "{}", new_names[n]);
            let now = if gone { directory.join(&new_names[n]) } else { path.clone() };
            assert!(if n == 3 { now.is_dir() } else { std::fs::read_to_string(now).unwrap() == n.to_string() });
        }
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "theirs");
    };
    as_landed(&landed);
    undo(steps);
    as_landed(&[]);
}

#[test]
fn a_file_of_another_user_leaves_the_rest_of_the_batch_on_hard_links() {
    for raced in [false, true] {
        let directory = TestDir::new("server-foreign");
        let (paths, new_names) = numbered(&directory, 12);
        let _mount = nfs(&directory);
        let held = serve(None, 0, false);
        held.0.refuse("old00", EPERM);
        held.0.refuse("old05", EPERM);
        let taken = directory.join("new07");
        if raced {
            held.0.take_late(&taken);
        }
        let (steps, result) = execute(planned(&paths, &new_names));
        // After an error the second foreign file is not renamed at all.
        let plain = if raced { vec!["new00"] } else { vec!["new00", "new05"] };
        assert_eq!((result.is_err(), held.0.names(Kind::Plain)), (raced, names(&plain)));
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), if raced { "other" } else { "7" });
        drop(held);
        undo(steps);
        assert!((0..12).all(|n| std::fs::read_to_string(&paths[n]).unwrap() == n.to_string()));
    }
}

#[test]
fn a_folder_and_a_link_among_files_keep_their_place_in_undo() {
    let directory = TestDir::new("server-mixed");
    let (paths, new_names) = numbered(&directory, 12);
    folders_at(&paths[1..2]);
    std::fs::remove_file(&paths[2]).unwrap();
    std::os::unix::fs::symlink("nowhere", &paths[2]).unwrap();
    let _mount = nfs(&directory);
    let held = serve(None, 8, false);
    let (steps, result) = execute(planned(&paths, &new_names));
    assert_eq!((result.unwrap(), landed_names(&steps)), (12, new_names.clone()));
    assert_eq!((asked(&held), held.0.names(Kind::Plain)), ([1, 11, 0, 1], vec!["new01".to_string()]));
    drop(held);
    assert_eq!(std::fs::read_link(directory.join("new02")).unwrap(), PathBuf::from("nowhere"));
    undo(steps);
    assert!(paths[1].is_dir() && paths[2].is_symlink() && paths[11].is_file());
}

#[test]
fn swaps_and_chains_on_a_server_keep_their_order_and_undo() {
    let directory = TestDir::new("server-swap");
    let old = ["a", "b", "c", "x", "y"];
    let paths = old.map(|name| directory.file(name, name));
    let _mount = nfs(&directory);
    let held = serve(None, 0, false);
    let (steps, result) = execute(planned(&paths, &names(&["b", "c", "a", "y", "x"])));
    result.unwrap();
    assert!(!held.0.helped());
    drop(held);
    for (was, now) in [("a", "b"), ("b", "c"), ("c", "a"), ("x", "y"), ("y", "x")] {
        assert_eq!(std::fs::read_to_string(directory.join(now)).unwrap(), was);
    }
    undo(steps);
    assert!(old.iter().all(|name| std::fs::read_to_string(directory.join(name)).unwrap() == *name));
}
