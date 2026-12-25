// An AirDrop send whose server goes silent, or that is cancelled, while it looks at its files before its program starts.
use super::*;
use crate::backend::jobwork::{capture, SendTransport, Work};
use crate::backend::menu_actions::remote::test_seams::HoldGuard;
use crate::backend::testdir::TestDir;
use crate::backend::iomount;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);

fn as_server(dir: &Path) -> iomount::BodyGuard {
    iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs s:/r rw\n",
        dir.display()
    ))
}

fn send(paths: &[String], items: Option<Vec<Selected>>) -> Send {
    Send { peer: "86:08:04:8a:2b:f4".into(), paths: paths.into(), request: 9, items }
}

// The code the window reads, the job's sentence and the files it can retry.
fn ending(rx: &Receiver<OpMsg>) -> (String, String, Vec<PathBuf>) {
    loop {
        if let OpMsg::JobDone { error, failed, line, .. } = rx.recv_timeout(LIMIT).expect("the send ended") {
            let (_, code, _) = airdrop::sent(&line).unwrap();
            return (code, error, failed.into_iter().map(|(path, _)| path).collect());
        }
    }
}

#[test]
fn a_silent_server_ends_the_send_and_a_retry_keeps_every_file() {
    let dir = TestDir::new("airdrop-silent-server");
    let paths = vec![dir.file("a.txt", "abc").to_string_lossy().into_owned(), dir.file("b.txt", "abc").to_string_lossy().into_owned()];
    let known = capture(&paths);
    let _mount = as_server(dir.path());
    let _stuck = iomount::test_hold_stuck(dir.path().to_path_buf());
    let silent = format!("{} is not responding.", dir.path().display());
    for (items, left) in [(None, Vec::new()), (Some(known), paths.iter().map(PathBuf::from).collect())] {
        let (tx, rx) = channel();
        background(1, send(&paths, items), Arc::new(AtomicBool::new(false)), tx);
        assert_eq!(ending(&rx), ("failed".into(), silent.clone(), left));
    }
    let mut work = Work::Send {
        peer: String::new(),
        name: String::new(),
        paths: paths.clone(),
        request: 9,
        selection: None,
        transport: SendTransport::AirDrop,
    };
    assert_eq!(work.retry(&[]), Ok(2));
    assert!(matches!(&work, Work::Send { selection: None, .. }) && work.paths() == paths);
}

// The look is held on a channel, as a silent server holds it, and Cancel answers while it is still held.
#[test]
fn cancel_answers_while_a_look_at_a_server_is_held() {
    let dir = TestDir::new("airdrop-held-look");
    let file = dir.file("a.txt", "abc");
    let paths = vec![file.to_string_lossy().into_owned()];
    let items = capture(&paths);
    let (_hold, _hits, started, _release) = HoldGuard::install(file, Some(dir.path().to_path_buf()));
    let (cancel, (tx, rx)) = (Arc::new(AtomicBool::new(false)), channel());
    let (job, root) = (Arc::clone(&cancel), dir.path().to_path_buf());
    std::thread::spawn(move || {
        let _mount = as_server(&root);
        background(1, send(&paths, Some(items)), job, tx);
    });
    started.recv_timeout(LIMIT).expect("the send looked at the file");
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(ending(&rx), ("cancelled".into(), "Send cancelled.".into(), Vec::new()));
    assert!(!iomount::is_stuck(dir.path(), Duration::from_secs(60)), "a cancelled look marked its server");
}

#[test]
fn a_file_replaced_since_the_menu_still_asks_for_a_new_menu() {
    let dir = TestDir::new("airdrop-replaced");
    let file = dir.file("a.txt", "abc");
    let paths = vec![file.to_string_lossy().into_owned()];
    let items = capture(&paths);
    std::fs::rename(dir.file("new", "new"), &file).unwrap();
    let (tx, rx) = channel();
    background(1, send(&paths, Some(items)), Arc::new(AtomicBool::new(false)), tx);
    let (code, error, _) = ending(&rx);
    assert_eq!((code, error), ("stale".into(), format!("{}: Selected item changed; reopen the menu.", paths[0])));
}
