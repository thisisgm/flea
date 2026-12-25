use super::super::{State, SaveReview};
use super::*;
use crate::backend::testdir::TestDir;
use crate::json::escape;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;

type Hook = Arc<dyn Fn(&Path, &str) + Send + Sync>;
static HOOKS: Mutex<Vec<(PathBuf, Hook)>> = Mutex::new(Vec::new());
thread_local! {
    static SILENCE: Cell<Duration> = const { Cell::new(iomount::CALL_DEADLINE) };
}

pub(in crate::backend::picker) fn silence() -> Duration {
    SILENCE.get()
}

// Every open and every look of an item passes here, on whichever thread makes it.
pub(in crate::backend::picker) fn note(path: &Path, what: &str) {
    let hooks: Vec<Hook> = HOOKS.lock().unwrap().iter()
        .filter(|(root, _)| path.starts_with(root)).map(|(_, hook)| Arc::clone(hook)).collect();
    hooks.iter().for_each(|hook| hook(path, what));
}

pub(in crate::backend::picker) struct Watch(PathBuf);
impl Drop for Watch {
    fn drop(&mut self) {
        HOOKS.lock().unwrap().retain(|(root, _)| *root != self.0);
    }
}
fn hook(root: &Path, hook: impl Fn(&Path, &str) + Send + Sync + 'static) -> Watch {
    HOOKS.lock().unwrap().push((root.into(), Arc::new(hook)));
    Watch(root.into())
}
pub(in crate::backend::picker) fn count(root: &Path) -> (Watch, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    (hook(root, move |path, what| log.lock().unwrap().push(format!("{what} {}", path.display()))), seen)
}
fn taken(seen: &Mutex<Vec<String>>, what: &str) -> usize {
    seen.lock().unwrap().iter().filter(|line| line.starts_with(what)).count()
}

fn mounted(dir: &TestDir, kind: &str) -> iomount::BodyGuard {
    iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:9 / {}/srv rw - {kind} nas:/x rw\n", dir.path().display()))
}
fn files(dir: &TestDir, folder: &str, count: usize) -> Vec<PathBuf> {
    dir.dir(folder);
    (0..count).map(|n| dir.file(&format!("{folder}/f{n:03}"), &"x".repeat(n))).collect()
}
fn select(paths: &[PathBuf]) -> String {
    let paths: Vec<_> = paths.iter().map(|path| format!(r#""{}""#, escape(&path.to_string_lossy()))).collect();
    format!(r#"{{"op":"select","id":1,"paths":[{}]}}"#, paths.join(","))
}
fn mark(path: &Path) -> String {
    format!(r#"{{"op":"mark","id":2,"path":"{}","multiple":true}}"#, escape(&path.to_string_lossy()))
}
const VALIDATE: &str = r#"{"op":"validate","id":3}"#;

#[test]
fn a_choice_opens_and_looks_at_each_new_item_once() {
    let dir = TestDir::new("picker-look-once");
    let here = files(&dir, "here", 5);
    let there = files(&dir, "srv/deep", 40);
    let _mounts = mounted(&dir, "fuse.sshfs");
    for paths in [here, there] {
        let (_watch, seen) = count(dir.path());
        let mut state = State::default();
        let cancel = Cancellation::default();
        let answer = state.handle(&select(&paths), &cancel).unwrap();
        assert_eq!((taken(&seen, "open"), taken(&seen, "look")), (paths.len(), paths.len()));
        assert!(state.marks.iter().map(|held| &held.path).eq(paths.iter()), "the marks keep the order asked");
        assert!(answer.contains(r#"f003","bytes":3}"#) && answer.ends_with(r#""removed":0,"skipped":[]"#), "{answer}");
    }
}

#[test]
fn one_more_mark_looks_at_every_earlier_mark_once() {
    let dir = TestDir::new("picker-look-add");
    let paths = files(&dir, "srv", 51);
    let _mounts = mounted(&dir, "nfs4");
    let mut state = State::default();
    let cancel = Cancellation::default();
    state.handle(&select(&paths[..50]), &cancel).unwrap();
    let (_watch, seen) = count(dir.path());
    state.handle(&mark(&paths[50]), &cancel).unwrap();
    assert_eq!((state.marks.len(), taken(&seen, "open"), taken(&seen, "look")), (51, 1, 51));
}

// A server that answers nothing until the sender goes.
fn silent(root: &Path) -> (Watch, std::sync::mpsc::Sender<()>) {
    let (release, held) = channel::<()>();
    let held: Mutex<Receiver<()>> = Mutex::new(held);
    (hook(root, move |_, _| { let _ = held.lock().unwrap().recv(); }), release)
}

#[test]
fn a_silent_server_ends_the_choice_and_leaves_the_next_one_free() {
    let (done, finished) = channel();
    std::thread::spawn(move || {
        let dir = TestDir::new("picker-look-silent");
        let far = files(&dir, "srv", 20);
        let near = files(&dir, "here", 2);
        let _mounts = mounted(&dir, "fuse.sshfs");
        let mut state = State::default();
        let cancel = Cancellation::default();
        state.handle(&select(&near[..1]), &cancel).unwrap();
        SILENCE.set(Duration::from_millis(100));
        let (_watch, release) = silent(&dir.join("srv"));
        let sentence = format!("{} is not responding.", dir.join("srv").display());
        assert_eq!(state.handle(&select(&far), &cancel).unwrap_err(), sentence);
        assert_eq!(state.marks.len(), 1, "a choice that failed leaves the marks alone");
        assert_eq!(state.handle(&mark(&far[0]), &cancel).unwrap_err(), sentence);
        let save = format!(r#"{{"op":"save","id":4,"folder":"{}","name":"f001"}}"#, escape(&dir.join("srv").to_string_lossy()));
        assert_eq!(state.handle(&save, &cancel).unwrap_err(), sentence);
        assert!(state.handle(&select(&near), &cancel).is_ok());
        assert_eq!(state.marks.len(), 2);
        drop(release);
        done.send(()).unwrap();
    });
    finished.recv_timeout(Duration::from_secs(20)).expect("the check must come back from a silent server");
}

#[test]
fn a_save_review_ends_when_its_server_falls_silent() {
    let dir = TestDir::new("picker-look-review");
    files(&dir, "srv", 2);
    let _mounts = mounted(&dir, "fuse.sshfs");
    let mut state = State::default();
    let cancel = Cancellation::default();
    let save = format!(r#"{{"op":"save","id":4,"folder":"{}","name":"f001"}}"#, escape(&dir.join("srv").to_string_lossy()));
    assert!(state.handle(&save, &cancel).unwrap().contains(r#""collision":true"#));
    let review = r#"{"op":"review","id":5,"review":4}"#;
    assert!(state.handle(review, &cancel).is_ok());
    SILENCE.set(Duration::from_millis(100));
    let (_watch, _release) = silent(&dir.join("srv"));
    assert!(state.handle(review, &cancel).unwrap_err().ends_with("/srv is not responding."));
    assert!(matches!(&state.save, Some(SaveReview { id: 4, .. })), "the review can be asked again");
}

#[test]
fn an_smb_choice_reads_the_folder_once_and_knows_its_files_by_number() {
    let dir = TestDir::new("picker-look-smb");
    let share = "1000/gvfs/smb-share:server=nas,share=s";
    let paths = files(&dir, share, 12);
    std::os::unix::fs::symlink(&paths[0], dir.join(share).join("link")).unwrap();
    let gio = dir.script("gio", &format!(
        "#!/bin/sh\necho run >> '{}'\nfor last; do :; done\ncd \"$last\" || exit 1\nfor f in *; do\nif [ -L \"$f\" ]; then t=symlink; else t=regular; fi\nprintf 'smb://nas/s/%s\\t%s\\t(%s)\\tunix::inode=%s\\n' \"$f\" $(stat -c %s \"$f\") $t $(stat -c %i \"$f\")\ndone\n",
        dir.join("runs").display()));
    gvfsroot::set_test_run_user(Some(dir.path()));
    gvfslist::set_test_gio_bin(Some(gio.to_string_lossy().into_owned()));
    let runs = || std::fs::read_to_string(dir.join("runs")).unwrap_or_default().lines().count();
    let mut state = State::default();
    let cancel = Cancellation::default();
    let (_watch, seen) = count(dir.path());
    let mut chosen = paths.clone();
    chosen.push(dir.join(share).join("link"));
    let answer = state.handle(&select(&chosen), &cancel).unwrap();
    assert!(answer.contains(r#"f007","bytes":7}"#), "{answer}");
    assert_eq!((runs(), state.marks.len()), (1, 13));
    assert_eq!(taken(&seen, "open"), 2, "only the link and its target are opened");

    // Edited: the same item. Another file under the name, or none: no longer the one chosen.
    std::fs::write(&paths[0], "longer than before").unwrap();
    std::fs::rename(&paths[1], dir.join("kept")).unwrap();
    std::fs::write(&paths[1], "another").unwrap();
    std::fs::rename(&paths[2], dir.join("gone")).unwrap();
    let answer = state.handle(VALIDATE, &cancel).unwrap();
    assert!(answer.contains(r#"f000","bytes":18}"#) && answer.ends_with(r#""removed":2"#), "{answer}");
    assert_eq!((runs(), state.marks.len()), (2, 11));
    gvfsroot::set_test_run_user(None);
    gvfslist::set_test_gio_bin(None);
}

#[test]
fn only_a_numbered_file_or_folder_answers_from_a_folder_read() {
    let row = |line: &str| numbered(line).map(|(name, row)| (String::from_utf8(name).unwrap(), row.inode, row.bytes, row.dir));
    assert_eq!(row("smb://n/s/a%20b\t3\t(regular)\tunix::inode=21"), Some(("a b".into(), 21, 3, false)));
    assert_eq!(row("smb://n/s/d\t0\t(directory)\tunix::inode=22"), Some(("d".into(), 22, 0, true)));
    for line in ["smb://n/s/l\t3\t(symlink)\tunix::inode=21", "smb://n/s/a\t3\t(regular)\tunix::inode=0",
        "smb://n/s/unix::inode=9\t3\t(regular)\t", "smb://n/s/a\t3\t(regular)"] {
        assert_eq!(row(line), None, "{line}");
    }
}
