//! A shared folder's private one stands outside it, so nothing is left there and the shared folder can go too.
use super::*;
use crate::backend::menu_actions::Selected;
use crate::backend::opsdispatch::run_link_held;
use crate::backend::pasteimage::execute_with_reader;
use crate::backend::renamecompat::test_fail_renameat2;
use crate::backend::testdir::TestDir;
use crate::backend::undo::leafclaim;
use crate::backend::undo::privatedir::{faults, inherited, PrivateDir};
use crate::backend::undo::{Entry, Journal, Step};
use std::ffi::OsStr;
use std::os::unix::fs::{fchown, PermissionsExt};
use std::path::Path;

const EXDEV: i32 = 18;
const CHILD: &str =
    "backend::undo::privatedir::place::tests::two_undos_of_a_paste_in_a_new_folder_child";
const CHILD_IN: &str = "FLEA_PRIVATEPLACE_PARENT";
const CHILD_OWN: &str = "FLEA_PRIVATEPLACE_OWN";

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode_of(path: &Path) -> u32 {
    path.symlink_metadata().unwrap().mode() & 0o7777
}

// A folder others can write to, in one only this user can.
fn shared(d: &TestDir) -> PathBuf {
    let dir = d.dir("shared");
    mode(&dir, 0o775);
    dir
}

// New Folder under this process's own umask, one paste into it, then z twice.
fn paste_and_undo_twice(parent: &Path, what: &str) {
    let (dir, steps) = crate::backend::newfolder::mkdir(parent, "").unwrap();
    assert_eq!(mode_of(&dir), 0o775, "the folder is group writable");
    let mut journal = Journal::new();
    let op = "mkdir".to_string();
    journal.push(Entry { op, steps });
    let meta = dir.metadata().unwrap();
    let shown = Selected::opened(&dir.to_string_lossy(), (meta.dev(), meta.ino()));
    if what == "image" {
        let read = || Ok(b"PNGDATA".to_vec());
        let (line, entry) = execute_with_reader(&dir, Some(shown), "a.png", read);
        journal.push(entry.expect(&line));
        assert_eq!(names(&dir), ["a.png"]);
        assert_eq!(mode_of(&dir.join("a.png")), 0o664, "the umask's own mode");
    } else {
        let source = parent.join("source");
        std::fs::write(&source, "mine").unwrap();
        let paths = vec![source.to_string_lossy().into_owned()];
        let policy = Default::default();
        let done = run_link_held(what, paths, dir.clone(), policy, None, Some(shown));
        assert_eq!((done.ok, done.note.as_str()), (1, ""), "{}", done.first_err);
        let op = "link".to_string();
        journal.push(Entry {
            op,
            steps: done.steps,
        });
        assert_eq!(names(&dir), ["source"], "{what}");
        assert_eq!(std::fs::read_to_string(dir.join("source")).unwrap(), "mine");
    }
    journal.undo().unwrap();
    assert!(names(&dir).is_empty(), "{what} left {:?}", names(&dir));
    journal.undo().unwrap();
    assert!(
        dir.symlink_metadata().is_err(),
        "New Folder went with {what}"
    );
}

// The child half: it runs only when the parent names a folder, in a process of its own.
#[test]
fn two_undos_of_a_paste_in_a_new_folder_child() {
    let Some(parent) = std::env::var_os(CHILD_IN).map(PathBuf::from) else {
        return;
    };
    // This process runs this one test, so its umask is nobody else's.
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o002));
    faults::OWN_ROOTS.set(std::env::var_os(CHILD_OWN).is_some());
    for what in ["relative", "absolute", "hard", "image"] {
        paste_and_undo_twice(&parent, what);
    }
}

// The umask is the whole process's, so a real one is set in a child test and never by a mode given afterwards.
#[test]
fn undo_takes_back_a_paste_and_then_its_new_folder_under_umask_002() {
    for own in [false, true] {
        let d = TestDir::new("privateplace-umask");
        let (parent, cache) = (d.dir("parent"), d.dir("cache"));
        mode(&cache, 0o700);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", CHILD, "--nocapture"])
            .env(CHILD_IN, &parent)
            .env("XDG_RUNTIME_DIR", "")
            .env("XDG_CACHE_HOME", &cache)
            .env("HOME", d.path());
        if own {
            // Nothing above the folder is this user's alone, so only the cache can take the private one.
            mode(&parent, 0o777);
            mode(d.path(), 0o777);
            child.env(CHILD_OWN, "1");
        }
        let result = child.output().expect("the child test runs");
        let said = String::from_utf8_lossy(&result.stdout);
        let passed = said.contains(&format!("test {CHILD} ... ok"));
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success() && passed, "{own}: {said}{error}");
        assert_eq!(names(&parent), ["source"], "{own}");
        let used = cache.join("flea/stage");
        assert_eq!(used.is_dir(), own, "the cache is written only when asked");
        if own {
            assert_eq!(mode_of(&used), 0o700);
            assert!(names(&used).is_empty(), "nothing stays in it");
        }
        mode(d.path(), 0o755);
    }
}

#[test]
fn the_named_roots_are_read_in_order_and_only_when_absolute() {
    let get = |name: &str| match name {
        "XDG_RUNTIME_DIR" => Some(PathBuf::from("relative")),
        "XDG_CACHE_HOME" => Some(PathBuf::from("/c")),
        "HOME" => Some(PathBuf::from("/h")),
        _ => None,
    };
    let spelled: Vec<PathBuf> = roots_from(&get)
        .into_iter()
        .map(|(base, below)| base.join(below.join("/")))
        .collect();
    let expected = ["/c/flea/stage", "/h/.cache/flea/stage"];
    assert_eq!(spelled, expected.map(PathBuf::from));
}

// A link, another writer's folder or another mount on the way ends the walk, and nothing is made past it.
#[test]
fn a_root_that_is_not_this_user_s_alone_is_never_used() {
    for spoiled in ["link", "shared", "mount", "none"] {
        let d = TestDir::new("privateplace-root");
        let (dir, base) = (shared(&d), d.dir("base"));
        let mut mount = mount_of(&open_dir(&dir).unwrap()).unwrap();
        match spoiled {
            "link" => {
                let real = d.dir("real");
                std::os::unix::fs::symlink(real, base.join("flea")).unwrap();
            }
            "shared" => mode(&d.dir("base/flea"), 0o770),
            "mount" => mount.id += 1,
            _ => {}
        }
        let found = reach((base.clone(), &["flea", "stage"]), mount);
        assert_eq!(found.is_some(), spoiled == "none", "{spoiled}");
        assert_eq!(base.join("flea/stage").exists(), spoiled == "none");
    }
}

// The nearest folder above that is this user's alone takes the private one, and it leaves both folders empty of it.
#[test]
fn a_private_folder_for_a_shared_one_stands_above_it_and_goes() {
    let d = TestDir::new("privateplace-above");
    let dir = shared(&d);
    let between = d.dir("shared/between");
    mode(&between, 0o777);
    let private = PrivateDir::within(&between, OsStr::new("a")).unwrap();
    std::fs::write(private.item(), "made").unwrap();
    let kept = private.place().0.unwrap();
    assert_eq!(kept.parent().unwrap().parent(), Some(d.path()));
    private.publish(&between.join("a")).unwrap();
    drop(private);
    assert_eq!(names(&between), ["a"]);
    assert_eq!(names(&dir), ["between"]);
    leafclaim::remove(&between.join("a"), |_| true).unwrap();
    assert!(names(&between).is_empty());
    let own = names(d.path());
    assert!(!own.iter().any(|name| name.contains("private")), "{own:?}");
}

// Two folders of one mount can still refuse to pass items: the work is then done inside the shared folder after all.
#[test]
fn a_drive_that_keeps_the_two_folders_apart_still_links_pastes_and_undoes() {
    for what in ["absolute", "hard", "image", "claim"] {
        let d = TestDir::new("privateplace-crosses");
        let (dir, source) = (shared(&d), d.file("source", "mine"));
        let path = dir.join("source");
        if what == "claim" {
            std::fs::write(&path, "made").unwrap();
        }
        test_fail_renameat2(EXDEV);
        match what {
            "claim" => drop(leafclaim::remove(&path, |_| true).unwrap()),
            "image" => {
                let read = || Ok(b"PNGDATA".to_vec());
                let (line, entry) = execute_with_reader(&dir, None, "source", read);
                assert!(matches!(
                    entry.expect(&line).steps[..],
                    [Step::MadeFile { .. }]
                ));
            }
            _ => {
                let paths = vec![source.to_string_lossy().into_owned()];
                let done = run_link_held(what, paths, dir.clone(), Default::default(), None, None);
                assert_eq!((done.ok, done.failed), (1, 0), "{}", done.first_err);
            }
        }
        assert_eq!(path.symlink_metadata().is_ok(), what != "claim", "{what}");
        let stayed = names(&dir).into_iter().filter(|name| name != "source");
        assert_eq!(
            stayed.count(),
            1,
            "the emptied one stays in the shared folder"
        );
    }
}

// What a shared folder gives its items it gives a pasted one too, though that one is made elsewhere.
#[test]
fn an_item_made_outside_gets_the_folder_s_group_and_access_list() {
    let d = TestDir::new("privateplace-inherits");
    let dir = shared(&d);
    let held = open_dir(&dir).unwrap();
    // Version 2, then tag, permissions and id for the owner, the group and everyone else: rwx, r-x and none.
    let mut list = vec![2, 0, 0, 0];
    for (tag, may) in [(1u8, 7u8), (4, 5), (0x20, 0)] {
        list.extend([tag, 0, may, 0, 0xff, 0xff, 0xff, 0xff]);
    }
    let make = |name: &str| {
        let read = || Ok(b"PNGDATA".to_vec());
        let (line, entry) = execute_with_reader(&dir, None, name, read);
        entry.expect(&line);
        assert!(!names(&dir).iter().any(|name| name.contains("private")));
        dir.join(name).symlink_metadata().unwrap()
    };
    let own = make("plain.png").gid();
    let groups = std::fs::read_to_string("/proc/self/status").unwrap();
    let groups = groups.lines().find_map(|line| line.strip_prefix("Groups:"));
    let mut groups = groups
        .unwrap()
        .split_whitespace()
        .map(|id| id.parse().unwrap());
    match groups.find(|id: &u32| *id != own) {
        Some(other) => {
            fchown(&held, None, Some(other)).unwrap();
            mode(&dir, 0o2775);
            assert_eq!(make("group.png").gid(), other);
        }
        None => eprintln!("SKIP the setgid half: this user is in one group"),
    }
    if let Err(error) = inherited::set_default_list(&held, Some(&list)) {
        assert_eq!(error.raw_os_error(), Some(95), "{error}");
        eprintln!("SKIP the access list half: this drive keeps none");
        return;
    }
    assert_eq!(make("list.png").mode() & 0o777, 0o640);
}
