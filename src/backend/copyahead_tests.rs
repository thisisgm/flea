// Small files of a server read ahead: which are, in what order they land, and what a silent server costs. No test waits on a clock to pass.
use super::{answers, copy, files, Faked, NFS};
use crate::backend::collide::remote_tests::sshfs_table;
use crate::backend::copyfile::ahead::{Hook, HOOK, SILENCE};
use crate::backend::iomount::{test_hold_body, BodyGuard};
use crate::backend::opsreq::OpMsg;
use crate::backend::testdir::TestDir;
use crate::backend::undo::Step;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

// `from` of the sandbox stands on sshfs, `to` on the local disk.
struct Server {
    _body: BodyGuard,
}
impl Server {
    fn at(d: &TestDir, hook: impl Fn(&Path) + Send + Sync + 'static) -> Self {
        HOOK.set(Some(Arc::new(hook) as Hook));
        Server {
            _body: test_hold_body(sshfs_table(&d.join("from"))),
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        HOOK.set(None);
        SILENCE.set(None);
    }
}

fn numbered(d: &TestDir, count: usize) -> Vec<PathBuf> {
    let srcs = files(d, count);
    for (n, src) in srcs.iter().enumerate() {
        std::fs::write(src, format!("body of {n}")).unwrap();
    }
    srcs
}

fn landed(to: &Path, count: usize) {
    for n in 0..count {
        let body = std::fs::read_to_string(to.join(format!("f{n}.txt"))).unwrap();
        assert_eq!(body, format!("body of {n}"));
    }
}

// What each file's own line says, and whether the copy ended as cancelled.
fn says(srcs: &[PathBuf], to: &Path, cancel: Arc<AtomicBool>) -> (Vec<String>, bool) {
    let (mut lines, mut ended) = (Vec::new(), None);
    for answer in answers(false, srcs, to, cancel) {
        match answer {
            OpMsg::Item { err, .. } => lines.push(err),
            OpMsg::TransferDone { cancelled, .. } => ended = Some(cancelled),
            _ => {}
        }
    }
    (lines, ended.expect("the copy answers"))
}

// Every file but the first of a window is looked at while the first one still waits, and they land in the old order.
#[test]
fn the_next_files_are_read_while_the_first_still_waits() {
    let d = TestDir::new("ahead-beside");
    let (srcs, to) = (numbered(&d, 16), d.dir("to"));
    let seen = Arc::new((Mutex::new(HashSet::new()), Condvar::new()));
    let looks = Arc::clone(&seen);
    let _server = Server::at(&d, move |file| {
        let (names, more) = &*looks;
        let mut names = names.lock().unwrap();
        names.insert(file.to_path_buf());
        more.notify_all();
        // Readers of the other shares must come by, which one reader alone could never see.
        if file.ends_with("f0.txt") {
            drop(more.wait_while(names, |names| names.len() < 8).unwrap());
        }
    });
    let (steps, ok, failed) = copy(&srcs, &to);
    assert_eq!((ok, failed, seen.0.lock().unwrap().len()), (16, 0, 16));
    landed(&to, 16);
    for (n, step) in steps.iter().enumerate() {
        assert!(matches!(step, Step::Copied { to: at, .. } if *at == to.join(format!("f{n}.txt"))));
    }
}

// The readers of a folder go through its held descriptor, and what the walk opens itself is not read ahead.
#[test]
fn a_folder_reads_ahead_only_its_small_whole_files() {
    let _fs = Faked::magic(NFS);
    let d = TestDir::new("ahead-folder");
    numbered(&d, 12);
    let (from, to) = (d.join("from"), d.dir("to"));
    std::fs::write(from.join("large.bin"), vec![7u8; 90 * 1024]).unwrap();
    std::fs::File::create(from.join("hole.bin"))
        .unwrap()
        .set_len(200 * 1024)
        .unwrap();
    std::os::unix::fs::symlink("f0.txt", from.join("link")).unwrap();
    let looked = Arc::new(Mutex::new(Vec::new()));
    let looks = Arc::clone(&looked);
    let _server = Server::at(&d, move |file| {
        looks.lock().unwrap().push(file.to_path_buf())
    });
    assert_eq!(copy(std::slice::from_ref(&from), &to).1, 1);
    landed(&to.join("from"), 12);
    assert!(looked.lock().unwrap().len() >= 10, "{looked:?}");
    let (large, hole) = (
        to.join("from/large.bin"),
        to.join("from/hole.bin").metadata().unwrap(),
    );
    assert_eq!(std::fs::read(large).unwrap(), vec![7u8; 90 * 1024]);
    assert_eq!(
        (hole.len(), std::os::unix::fs::MetadataExt::blocks(&hole)),
        (200 * 1024, 0)
    );
    assert!(to.join("from/link").is_symlink());
}

// A name that is taken is neither read nor touched, and one file that fails does not stop the others.
#[test]
fn a_taken_name_is_not_read_and_a_lost_file_fails_alone() {
    let d = TestDir::new("ahead-taken");
    let (srcs, to) = (numbered(&d, 10), d.dir("to"));
    std::fs::write(to.join("f3.txt"), "mine").unwrap();
    let looked = Arc::new(Mutex::new(Vec::new()));
    let looks = Arc::clone(&looked);
    let _server = Server::at(&d, move |file| {
        looks.lock().unwrap().push(file.to_path_buf());
        if file.ends_with("f5.txt") {
            let _ = std::fs::remove_file(file);
        }
    });
    let (steps, ok, failed) = copy(&srcs, &to);
    assert_eq!((steps.len(), ok, failed), (8, 8, 2));
    assert_eq!(std::fs::read_to_string(to.join("f3.txt")).unwrap(), "mine");
    assert!(!looked.lock().unwrap().contains(&srcs[3]) && !to.join("f5.txt").exists());
}

// The reader of f0 never answers: the copy names the silent mount for every file and leaves nothing behind.
#[test]
fn a_silent_server_ends_the_copy_with_its_name() {
    let d = TestDir::new("ahead-silent");
    let (srcs, to) = (numbered(&d, 20), d.dir("to"));
    let (never, held) = channel::<()>();
    let held = Mutex::new(held);
    let _server = Server::at(&d, move |_| {
        let _ = held.lock().unwrap().recv();
    });
    SILENCE.set(Some(Duration::from_millis(50)));
    let said = says(&srcs, &to, Arc::new(AtomicBool::new(false)));
    let silent = format!("{} is not responding.", d.join("from").display());
    assert_eq!(said, (vec![silent; 20], false));
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0);
    drop(never);
}

// With the limit still far away, Cancel alone ends the wait.
#[test]
fn cancel_ends_a_wait_for_a_silent_server() {
    let d = TestDir::new("ahead-cancel");
    let (srcs, to) = (numbered(&d, 20), d.dir("to"));
    let (never, held) = channel::<()>();
    let held = Mutex::new(held);
    let cancel = Arc::new(AtomicBool::new(false));
    let pressed = Arc::clone(&cancel);
    let _server = Server::at(&d, move |_| {
        pressed.store(true, Ordering::Relaxed);
        let _ = held.lock().unwrap().recv();
    });
    SILENCE.set(Some(Duration::from_secs(3600)));
    assert_eq!(says(&srcs, &to, cancel), (Vec::new(), true));
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0);
    drop(never);
}
