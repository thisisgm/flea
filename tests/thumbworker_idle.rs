// Drive the production worker with its real request socket and an isolated idle timeout.
use flea::fdpass;
use std::{
    io::Read,
    os::unix::net::UnixStream,
    process::{Command, Stdio},
    time::Duration,
};

#[test]
fn video_worker_exits_cleanly_while_the_request_socket_is_still_open() {
    let (mine, theirs) = fdpass::pair().unwrap();
    let mut worker = Command::new(env!("CARGO_BIN_EXE_flea"))
        .arg("--thumb-worker")
        .env("FLEA_THUMB_WORKER_IDLE_MS", "50")
        .stdin(Stdio::from(theirs))
        .spawn()
        .unwrap();
    let mut socket = UnixStream::from(mine);
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut first = [0];
    socket.read_exact(&mut first).unwrap();
    if matches!(first[0], b'L' | flea::forkjail::NO_LANDLOCK) {
        assert!(!worker.wait().unwrap().success());
        eprintln!("SKIP video worker idle exit: missing decoder library or Landlock");
        return;
    }
    assert_eq!(first, [flea::forkjail::READY]);
    let end = socket.read(&mut first);
    drop(socket);
    assert!(worker.wait().unwrap().success());
    assert_eq!(end.unwrap(), 0);
}
