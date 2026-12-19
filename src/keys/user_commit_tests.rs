//! The keys.toml swap under contention: a writer paused at any step never loses a file somebody else wrote meanwhile.
use super::commit::hook::{self, Step};
use super::*;
use crate::backend::testdir::TestDir;
use crate::keys::user::{parse, Chord, Stroke};
use crate::keys::CONTROL;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const OLD: &str = "# mine\n";
const THEIRS: &str = "# theirs\n[[ctrl]]\nkey = \"F9\"\naction = \"settings\"\n";

fn change(key: &str) -> Change {
    let stroke = Stroke::new(key, CONTROL).expect("stroke");
    parse(OLD)
        .add_key(&stroke, "settings", &Chord::Free)
        .expect("add")
}

// ls -A of the sandbox, sorted: a write that ends, either way, leaves no name of its own behind.
fn names(dir: &TestDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir.path())
        .expect("dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

// Runs one save that stops once at `step` for `meanwhile`, with or without the filesystem's atomic swap.
fn save_while(
    path: &Path,
    then: &Seen,
    swap: bool,
    step: Step,
    meanwhile: impl FnOnce() + 'static,
) -> Result<Saved, Refusal> {
    let mut meanwhile = Some(meanwhile);
    hook::at(move |reached| {
        if reached == step
            && let Some(act) = meanwhile.take()
        {
            act();
        }
    });
    hook::without_exchange(!swap);
    let saved = save(path, then, &change("F11"));
    hook::without_exchange(false);
    hook::at(|_| {});
    saved
}

#[test]
fn an_edit_made_while_a_write_is_staged_is_kept_whichever_way_it_was_made() {
    type Edit = fn(&Path);
    let in_place: Edit = |file| fs::write(file, THEIRS).expect("edit");
    let renamed_over: Edit = |file| {
        let staged = file.with_extension("theirs");
        fs::write(&staged, THEIRS).expect("stage");
        fs::rename(&staged, file).expect("rename");
    };
    let recreated: Edit = |file| {
        fs::remove_file(file).expect("remove");
        fs::write(file, THEIRS).expect("recreate");
    };
    for swap in [true, false] {
        for (edit, how) in [
            (in_place, "in place"),
            (renamed_over, "renamed over"),
            (recreated, "recreated"),
        ] {
            let d = TestDir::new("keys-raced");
            let file = d.file("keys.toml", OLD);
            let before = names(&d);
            let then = seen(&file).expect("seen");
            let theirs = file.clone();
            let saved = save_while(&file, &then, swap, Step::Staged, move || edit(&theirs));
            assert_eq!(saved, Err(Refusal::Changed), "{how}, swap {swap}");
            assert_eq!(
                fs::read_to_string(&file).expect("file"),
                THEIRS,
                "{how}, swap {swap}"
            );
            assert_eq!(names(&d), before, "{how}, swap {swap}");
        }
    }
}

#[test]
fn a_file_removed_while_a_write_is_staged_stays_removed() {
    for swap in [true, false] {
        let d = TestDir::new("keys-gone");
        let file = d.file("keys.toml", OLD);
        let then = seen(&file).expect("seen");
        let theirs = file.clone();
        let saved = save_while(&file, &then, swap, Step::Staged, move || {
            fs::remove_file(&theirs).expect("remove");
        });
        assert!(saved.is_err(), "swap {swap}: {saved:?}");
        assert_eq!(seen(&file), Ok(Seen::Absent), "swap {swap}");
        assert_eq!(names(&d).len(), 1, "swap {swap}: only the marker stays");
    }
}

#[test]
fn a_link_pointed_elsewhere_while_a_write_is_staged_keeps_both_files() {
    for swap in [true, false] {
        let d = TestDir::new("keys-relinked");
        let first = d.file("first.toml", OLD);
        let second = d.file("second.toml", THEIRS);
        let link = d.join("keys.toml");
        std::os::unix::fs::symlink(&first, &link).expect("link");
        let before = names(&d);
        let then = seen(&link).expect("seen");
        let (moved, target) = (link.clone(), second.clone());
        let saved = save_while(&link, &then, swap, Step::Staged, move || {
            fs::remove_file(&moved).expect("unlink");
            std::os::unix::fs::symlink(&target, &moved).expect("relink");
        });
        assert_eq!(saved, Err(Refusal::Changed), "swap {swap}");
        assert_eq!(
            fs::read_to_string(&first).expect("first"),
            OLD,
            "swap {swap}"
        );
        assert_eq!(
            fs::read_to_string(&second).expect("second"),
            THEIRS,
            "swap {swap}"
        );
        assert_eq!(names(&d), before, "swap {swap}");
    }
}

#[test]
fn a_file_made_by_someone_else_while_the_first_one_is_staged_is_kept() {
    let d = TestDir::new("keys-first");
    let file = d.join("keys.toml");
    let theirs = file.clone();
    let saved = save_while(&file, &Seen::Absent, true, Step::Staged, move || {
        fs::write(&theirs, THEIRS).expect("appear");
    });
    assert_eq!(saved, Err(Refusal::Changed));
    assert_eq!(fs::read_to_string(&file).expect("file"), THEIRS);
    assert_eq!(names(&d).len(), 2, "the marker and their file");
}

#[test]
fn the_swap_and_the_plain_rename_both_write_and_leave_one_file() {
    for swap in [true, false] {
        let d = TestDir::new("keys-plain");
        let file = d.file("keys.toml", OLD);
        let then = seen(&file).expect("seen");
        assert_eq!(
            save_while(&file, &then, swap, Step::Staged, || {}),
            Ok(Saved::Written)
        );
        let now = fs::read_to_string(&file).expect("file");
        assert!(
            now.starts_with(OLD) && parse(&now).bindings.len() == 1,
            "{now}"
        );
        assert_eq!(names(&d).len(), 2, "swap {swap}");
    }
}

// Two windows save from the same reading. The second waits for the first, then finds the file changed: one edit
// lands whole and the other is refused, where both once shared a temp name and one silently undid the other.
#[test]
fn two_writers_from_one_reading_take_turns_and_only_the_first_writes() {
    let d = TestDir::new("keys-queue");
    let file = d.file("keys.toml", OLD);
    let then = seen(&file).expect("seen");
    let (locked, at_lock) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let second_done = Arc::new(AtomicBool::new(false));
    let first = std::thread::spawn({
        let (file, then, second_done) = (file.clone(), then.clone(), second_done.clone());
        move || {
            hook::at(move |step| {
                if step == Step::Locked {
                    locked.send(()).expect("signal");
                    released.recv().expect("release");
                    // The second writer has had its time and is still waiting for this one's lock.
                    assert!(!second_done.load(Ordering::SeqCst));
                }
            });
            save(&file, &then, &change("F11"))
        }
    });
    at_lock.recv().expect("the first writer holds the lock");
    let second = std::thread::spawn({
        let (file, then, second_done) = (file.clone(), then.clone(), second_done.clone());
        move || {
            let saved = save(&file, &then, &change("F12"));
            second_done.store(true, Ordering::SeqCst);
            saved
        }
    });
    std::thread::sleep(Duration::from_millis(150));
    release.send(()).expect("release");
    assert_eq!(first.join().expect("first"), Ok(Saved::Written));
    assert_eq!(second.join().expect("second"), Err(Refusal::Changed));
    let now = parse(&fs::read_to_string(&file).expect("file"));
    assert_eq!(now.bindings.len(), 1);
    assert_eq!(now.bindings[0].keys(), "ctrl-f11");
    assert_eq!(names(&d).len(), 2, "the marker and the file");
}

// Another process holds the folder's lock, as a second Flea does while it writes: this one waits for it.
#[test]
fn a_writer_waits_for_another_process_lock_on_the_folder() {
    let d = TestDir::new("keys-flock");
    let file = d.file("keys.toml", OLD);
    let then = seen(&file).expect("seen");
    let held = fs::File::open(d.path()).expect("folder");
    assert!(crate::uistore::try_lock_exclusive(&held).expect("lock"));
    let holder = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        drop(held);
    });
    let started = std::time::Instant::now();
    assert_eq!(save(&file, &then, &change("F11")), Ok(Saved::Written));
    assert!(
        started.elapsed() >= Duration::from_millis(100),
        "{:?}",
        started.elapsed()
    );
    holder.join().expect("holder");
}

#[test]
fn staged_files_take_names_no_other_write_holds_and_never_remove_anothers() {
    let d = TestDir::new("keys-temp");
    let target: PathBuf = d.join("keys.toml");
    let one = super::commit::Temp::new(&target, 0o600, "one\n").expect("one");
    let two = super::commit::Temp::new(&target, 0o600, "two\n").expect("two");
    assert_ne!(one.path(), two.path());
    // Somebody else's file under the first name outlives the write that once owned it.
    let taken = one.path().to_owned();
    fs::remove_file(&taken).expect("remove");
    fs::write(&taken, "theirs\n").expect("theirs");
    drop(one);
    assert_eq!(fs::read_to_string(&taken).expect("theirs"), "theirs\n");
    let own = two.path().to_owned();
    drop(two);
    assert!(!own.exists());
}

// A second external save after our swap replaced the file again: rolling back would clobber the newest edit.
#[test]
fn a_second_external_save_while_rolling_back_keeps_the_newer_file() {
    const NEWER: &str = "# newest\n[[ctrl]]\nkey = \"F12\"\naction = \"settings\"\n";
    let d = TestDir::new("keys-rollback-race");
    let file = d.file("keys.toml", OLD);
    let then = seen(&file).expect("seen");
    let before = names(&d);
    let (first, second, staged) = (file.clone(), file.clone(), file.with_extension("newer"));
    let mut edit_one = Some(move || fs::write(&first, THEIRS).expect("first edit"));
    let mut edit_two = Some(move || {
        fs::write(&staged, NEWER).expect("stage second edit");
        fs::rename(&staged, &second).expect("rename second edit");
    });
    hook::at(move |step| match step {
        Step::Staged => {
            if let Some(act) = edit_one.take() {
                act();
            }
        }
        Step::Swapped => {
            if let Some(act) = edit_two.take() {
                act();
            }
        }
        Step::Locked => {}
    });
    let saved = save(&file, &then, &change("F11"));
    hook::at(|_| {});
    assert_eq!(saved, Err(Refusal::Changed));
    assert_eq!(fs::read_to_string(&file).expect("file"), NEWER);
    assert_eq!(names(&d), before);
}
