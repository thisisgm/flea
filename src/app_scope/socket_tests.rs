use super::*;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::Instant;

fn production_config(fixture: &Fixture) -> Config<'_> {
    Config {
        probe_budget: probe::PROBE_BUDGET,
        ..fixture.config()
    }
}

#[test]
fn a_full_manager_socket_queue_falls_back_without_waiting_for_an_accept() {
    let fixture = Fixture::new();
    // SAFETY: the listener owns a bound socket and remains alive through the call.
    assert_eq!(unsafe { libc::listen(fixture.socket.as_raw_fd(), 0) }, 0);
    let _queued = UnixStream::connect(&fixture.socket_path).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let config = production_config(&fixture);
    let target = fixture.target.as_os_str();
    let timeout = Duration::from_millis(200);
    thread::scope(|scope| {
        scope.spawn(move || {
            let start = Instant::now();
            let child = command_with_args_in(target, "test", ["literal"], &config, &mut Batch::default());
            send.send((child, start.elapsed())).unwrap();
        });
        let result = receive.recv_timeout(timeout);
        if result.is_err() {
            // Free the queue slot so the old blocking implementation could also be joined.
            fixture.socket.accept().unwrap();
        }
        let (child, elapsed) = result.expect("launch preparation blocked on a full socket queue");
        assert!(elapsed < timeout, "{elapsed:?}");
        assert_eq!(child.get_program(), target);
        assert_eq!(child.get_args().collect::<Vec<_>>(), ["literal"]);
    });
}

#[test]
fn a_disconnecting_manager_falls_back_and_executes_the_target_once() {
    let fixture = Fixture::new();
    let listener = fixture.socket.try_clone().unwrap();
    let manager = thread::spawn(move || drop(listener.accept().unwrap()));
    let target = fixture
        .dir
        .script("bin/once", "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$2\"\n");
    let record = fixture.dir.join("record");
    let args = [OsStr::new("literal"), record.as_os_str()];
    let mut child = command_with_args_in(
        target.as_os_str(),
        "test",
        args,
        &production_config(&fixture),
        &mut Batch::default(),
    );
    assert_eq!(child.get_program(), target.as_os_str());
    assert!(child.status().unwrap().success());
    assert_eq!(std::fs::read(&record).unwrap(), b"literal\n");
    manager.join().unwrap();
}

#[test]
fn an_unresponsive_manager_falls_back_without_hanging() {
    let fixture = Fixture::new();
    let start = Instant::now();
    let target = fixture.target.as_os_str();
    direct(command_in(target, "test", &production_config(&fixture)), target);
    assert!(start.elapsed() < Duration::from_millis(200));
}

#[test]
fn probe_budget_rejects_a_delayed_reply_and_accepts_within_budget() {
    let fixture = Fixture::new();
    let euid = fixture.config().euid;
    let listener = fixture.socket.try_clone().unwrap();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let manager = thread::spawn(move || {
        let _ = ready_tx.send(());
        for delay in [Duration::from_millis(80), Duration::from_millis(10)] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let _ = BufReader::new(&stream).read_until(b'\n', &mut request);
            thread::sleep(delay);
            let _ = stream.write_all(b"OK 0123456789abcdef0123456789abcdef\r\n");
        }
    });
    ready_rx.recv().unwrap();
    assert!(!probe::manager_is_live(
        &fixture.socket_path,
        euid,
        Duration::from_millis(20),
    ));
    assert!(probe::manager_is_live(
        &fixture.socket_path,
        euid,
        Duration::from_secs(2),
    ));
    manager.join().unwrap();
}
