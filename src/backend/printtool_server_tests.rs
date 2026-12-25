use super::*;
use crate::backend::menu_actions::remote::test_seams::HoldGuard;
use crate::backend::printtool::{publish, Sources};
use crate::backend::{durable, testdir::TestDir};
use std::cell::Cell;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;

fn sshfs_at(mount: &Path) -> iomount::BodyGuard {
    iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs u@h:/ rw\n",
        mount.display()
    ))
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn sparse(path: &Path, bytes: u64) {
    std::fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

#[test]
fn a_server_source_is_staged_whole_and_a_cancel_leaves_no_copy() {
    let d = TestDir::new("print-tool-server-stage");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let photo = d.file("share/photo.jpg", &"pixels".repeat(100_000));
    stage(&photo, &d.join("whole.jpg"), &|| false).unwrap();
    assert_eq!(std::fs::read(d.join("whole.jpg")).unwrap(), std::fs::read(&photo).unwrap());

    let local = d.file("local.jpg", "pixels");
    for source in [&photo, &local] {
        assert_eq!(stage(source, &d.join("stopped.jpg"), &|| true).unwrap_err(), "cancelled");
        assert!(!d.join("stopped.jpg").exists(), "a cancelled copy never starts");
    }

    // The cancel comes only once the copy is on disk, and 1 GiB is far from done at the next look.
    let (large, partial) = (share.join("large.tif"), d.join("partial.tif"));
    sparse(&large, GIB);
    assert_eq!(stage(&large, &partial, &|| partial.exists()).unwrap_err(), "cancelled");
    let end = Instant::now() + Duration::from_secs(20);
    while partial.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!partial.exists(), "the worker takes its partial copy away");
}

#[test]
fn a_cancel_stops_a_local_copy_and_a_late_open_makes_no_file() {
    let d = TestDir::new("print-tool-local-cancel");
    let (large, partial) = (d.join("large.tif"), d.join("partial.tif"));
    sparse(&large, GIB);
    assert_eq!(stage(&large, &partial, &|| partial.exists()).unwrap_err(), "cancelled");
    assert!(!partial.exists());
    // A file already at the name would answer first if the copy were made before the look at the cancel.
    let taken = d.file("taken.jpg", "kept");
    assert_eq!(copy(&large, &taken, Some(u64::MAX), &|| true, &|| {}).unwrap_err(), "cancelled");
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "kept");
}

#[test]
fn a_cancel_before_the_call_never_starts_its_worker() {
    let d = TestDir::new("print-tool-no-worker");
    let _held = sshfs_at(d.path());
    let (ran, seen) = channel();
    let ended = iomount::call_paced_until(d.path(), &mounts(), "convert", Duration::from_secs(600), &|| true, move |_| ran.send(()));
    assert_eq!(ended.unwrap_err().msg, "cancelled");
    assert!(seen.recv().is_err(), "the work was dropped, not run");
}

// The server never answers here, so only the cancel can end the wait, and the mount is not blamed for it.
#[test]
fn a_cancel_ends_a_wait_on_a_silent_server() {
    let d = TestDir::new("print-tool-silent");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let (release, silent) = channel::<()>();
    let asked = Cell::new(0);
    let stop = || asked.replace(asked.get() + 1) > 1;
    let ended = iomount::call_paced_until(&share, &mounts(), "convert", Duration::from_secs(600), &stop, move |_| {
        let _ = silent.recv();
    });
    assert_eq!(ended.unwrap_err().msg, "cancelled");
    assert!(!iomount::is_stuck(&share, Duration::from_secs(600)));
    drop(release);
}

#[test]
fn a_cancel_ends_the_menu_check_on_a_silent_server() {
    let d = TestDir::new("print-tool-menu-silent");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let photo = d.file("share/photo.jpg", "pixels");
    let item = Selected::inspect(photo.to_str().unwrap()).unwrap();
    let (_hold, _, started, release) = HoldGuard::install(photo.clone(), None);
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&cancel);
    // The late release only ends the test when nothing guards the check.
    let presser = std::thread::spawn(move || {
        started.recv().unwrap();
        stop.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(4));
        let _ = release.send(());
    });
    let (mime, aliases) = (crate::backend::mime::Db::load(), crate::backend::aliases::Aliases::load());
    let began = Instant::now();
    let kinds = Sources { selection: Ok(Some(vec![item])), mime: &mime, aliases: &aliases }.kinds(&[photo], &cancel);
    let waited = began.elapsed();
    presser.join().unwrap();
    assert_eq!(kinds.unwrap_err(), "cancelled");
    assert!(waited < Duration::from_secs(4), "answered while the server was still silent: {waited:?}");
}

#[test]
fn a_server_known_to_be_silent_is_not_asked_for_sizes() {
    let d = TestDir::new("print-tool-sizes");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let photo = d.file("share/photo.jpg", "pixels");
    let cancel = AtomicBool::new(false);
    assert_eq!(size(&photo, &cancel), 6);
    let _stuck = iomount::test_hold_stuck(share);
    assert_eq!(size(&photo, &cancel), 0);
}

#[test]
fn one_file_that_moves_keeps_the_others_on_its_link_alive() {
    let d = TestDir::new("print-tool-shared-link");
    let _held = sshfs_at(d.path());
    let silence = Duration::from_secs(1);
    let (table, mount) = (mounts(), d.path().to_path_buf());
    let done = Arc::new(AtomicBool::new(false));
    let moving = {
        let (table, mount, done) = (Arc::clone(&table), mount.clone(), Arc::clone(&done));
        std::thread::spawn(move || {
            iomount::call_paced_until(&mount.clone(), &table, "convert", silence, &|| false, move |pace| {
                let answering = Answering::join(mount, pace);
                while !done.load(Ordering::Relaxed) {
                    answering.beat();
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        })
    };
    let waits = |wait: Duration| {
        let mount = mount.clone();
        iomount::call_paced_until(&mount.clone(), &table, "convert", silence, &|| false, move |pace| {
            let _answering = Answering::join(mount, pace);
            std::thread::sleep(wait);
        })
    };
    let slow = waits(silence * 5 / 2);
    done.store(true, Ordering::Relaxed);
    moving.join().unwrap().unwrap();
    slow.expect("the link was slow, not silent");
    let began = Instant::now();
    let silent = waits(silence * 5).unwrap_err();
    assert!(silent.msg.ends_with("is not responding."), "{}", silent.msg);
    assert!(began.elapsed() < silence * 3, "nothing moves on the link, so the limit counts again");
}

#[test]
fn a_copy_reports_each_small_step() {
    let d = TestDir::new("print-tool-steps");
    let source = d.file("photo.jpg", &"x".repeat(4 * STEP_BYTES));
    let steps = Cell::new(0);
    copy(&source, &d.join("copy.jpg"), Some(u64::MAX), &|| false, &|| steps.set(steps.get() + 1)).unwrap();
    assert_eq!(steps.get(), 4);
}

#[test]
fn a_server_copy_is_held_to_its_size_and_to_the_local_room() {
    let d = TestDir::new("print-tool-limit");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let out = d.join("grown.jpg");
    let source = d.file("share/grows.jpg", "small");
    let grown = std::fs::OpenOptions::new().append(true).open(&source).unwrap();
    // The first look at the cancel comes after the size is read, so the file grows right behind that.
    let stopped = || {
        grown.set_len(3 * GROWTH_BYTES).unwrap();
        false
    };
    assert_eq!(copy(&source, &out, Some(u64::MAX), &stopped, &|| {}).unwrap_err(), "that file is larger than the copy limit");
    assert!(!out.exists(), "the partial copy goes");

    let free = fsinfo::read(d.path()).unwrap().free;
    let huge = share.join("huge.tif");
    sparse(&huge, free + 64 * GIB);
    let refused = stage(&huge, &out, &|| false).unwrap_err();
    assert!(refused.contains("this computer has"), "{refused}");
    assert!(!out.exists());
}

#[test]
fn a_result_for_sshfs_goes_up_hidden_and_never_replaces() {
    let d = TestDir::new("print-tool-upload");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    // The folder behind a local link is the same server.
    let link = d.join("link");
    std::os::unix::fs::symlink(&share, &link).unwrap();
    let cancel = AtomicBool::new(false);
    for (n, folder) in [&share, &link].into_iter().enumerate() {
        let (first, second) = (d.file("first.png", "first"), d.file("second.png", "second"));
        let name = format!("photo-{n}.png");
        let dest = folder.join(&name);
        // The hook runs in front of the step that gives the result its name.
        let (seen, up) = channel();
        let at = share.clone();
        renamecompat::test_fail_renameat2(renamecompat::EINVAL);
        renamecompat::test_before_fallback_link(Some(Box::new(move || seen.send(names(&at)).unwrap())));
        publish(&first, &dest, &cancel).unwrap();
        let up = up.recv().unwrap();
        let hidden = up.iter().filter(|name| name.starts_with(copystage::PREFIX)).count();
        assert_eq!((hidden, up.contains(&name)), (1, false), "{up:?}");
        assert!(!first.exists());
        assert_eq!(publish(&second, &dest, &cancel).unwrap_err(), "already exists");
        assert!(second.exists(), "kept for its copy name");
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "first");
    }
    assert_eq!(names(&share), ["photo-0.png", "photo-1.png"]);
}

#[test]
fn an_upload_passes_over_a_hidden_name_it_did_not_make() {
    let d = TestDir::new("print-tool-part-taken");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let staged = d.file("made.png", "result");
    let next = copystage::next_leaf();
    let (stem, seq) = next.rsplit_once('-').unwrap();
    let seq: u64 = seq.parse().unwrap();
    let taken: Vec<String> = (1..=3).map(|n| format!("{stem}-{}", seq + n)).collect();
    for name in &taken { d.file(&format!("share/{name}"), "somebody else's"); }
    publish(&staged, &share.join("photo.png"), &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read_to_string(share.join("photo.png")).unwrap(), "result");
    for name in &taken { assert_eq!(std::fs::read_to_string(share.join(name)).unwrap(), "somebody else's"); }
    assert_eq!(names(&share).len(), 4);
}

#[test]
fn an_upload_confirms_its_folder_or_takes_the_result_back() {
    let d = TestDir::new("print-tool-confirm");
    let share = d.dir("share");
    let _held = sshfs_at(&share);
    let staged = d.file("made.png", "result");
    let dest = share.join("photo.png");
    durable::test_reset();
    durable::test_set_fail_dirs(true);
    let refused = publish(&staged, &dest, &AtomicBool::new(false)).unwrap_err();
    durable::test_set_fail_dirs(false);
    assert!(refused.contains("did not confirm"), "{refused}");
    assert_eq!(names(&share), Vec::<String>::new());
    assert!(staged.exists());
    publish(&staged, &dest, &AtomicBool::new(false)).unwrap();
    assert_eq!(durable::test_counts().1, 2, "one folder flush for each upload");
    durable::test_reset();
}
