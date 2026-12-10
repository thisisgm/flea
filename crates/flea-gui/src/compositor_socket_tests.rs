//! Direct Hyprland .socket.sock IPC, timeout bounding, plain/JSON parsing, and zero-spawn non-Hyprland startup.
use super::*;
use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

fn poisoned_command(root: &tests::Fixture, marker: &Path) -> PathBuf {
    let path = root.0.join("forbid-hyprctl");
    let written = Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s' \"$2\" > \"$1\" && chmod 700 \"$1\"",
            "sh",
        ])
        .arg(&path)
        .arg(format!(
            "#!/bin/sh\necho spawned >> \"{}\"\nexit 1\n",
            marker.display()
        ))
        .status()
        .unwrap();
    assert!(written.success());
    path
}

fn spawn_query_server(
    socket: PathBuf,
    replies: Arc<Mutex<(String, String)>>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Vec<String>> {
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        let mut requests = Vec::new();
        while let Ok((mut stream, _)) = listener.accept() {
            if stop.load(Ordering::Acquire) {
                break;
            }
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut req = String::new();
            let _ = stream.read_to_string(&mut req);
            let (rounding_reply, anim_reply) = replies.lock().unwrap().clone();
            let body = if req.contains("decoration:rounding") {
                rounding_reply
            } else if req.contains("animations:enabled") {
                anim_reply
            } else {
                String::new()
            };
            requests.push(req);
            let _ = stream.write_all(body.as_bytes());
        }
        requests
    })
}

fn stop_query_server(
    socket: &Path,
    stop: &AtomicBool,
    handle: std::thread::JoinHandle<Vec<String>>,
) -> Vec<String> {
    stop.store(true, Ordering::Release);
    let _ = UnixStream::connect(socket);
    handle.join().unwrap()
}

#[test]
fn direct_socket_queries_rounding_and_animations_without_spawning_hyprctl() {
    let root = tests::Fixture::new();
    let marker = root.0.join("hyprctl-spawned");
    let command = poisoned_command(&root, &marker);
    let event_sock = root.socket();
    let query_sock = query_socket(&event_sock);
    let event_listener = UnixListener::bind(&event_sock).unwrap();
    let replies = Arc::new(Mutex::new((
        r#"{"option": "decoration:rounding", "int": 12, "set": true }"#.to_string(),
        r#"{"option": "animations:enabled", "bool": false, "set": true }"#.to_string(),
    )));
    let stop = Arc::new(AtomicBool::new(false));
    let server = spawn_query_server(query_sock.clone(), replies.clone(), stop.clone());

    let (send, updates) = mpsc::channel();
    let service = Service::at(Some(event_sock), command, move |reading| {
        send.send(reading).is_ok()
    })
    .unwrap();
    let (mut event_stream, _) = event_listener.accept().unwrap();

    let first = updates.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        first,
        Reading {
            corner: 12.,
            animations: false,
        }
    );

    // Reload triggers a second direct socket read, still without spawning hyprctl.
    *replies.lock().unwrap() = (
        "int: 6\nset: true\n".to_string(),
        "bool: true\nset: true\n".to_string(),
    );
    event_stream.write_all(b"configreloaded>>\n").unwrap();
    let second = updates.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        second,
        Reading {
            corner: 6.,
            animations: true,
        }
    );

    drop(service);
    let requests = stop_query_server(&query_sock, &stop, server);
    assert!(
        !marker.exists(),
        "direct .socket.sock IPC must never fork-exec hyprctl"
    );
    assert_eq!(
        requests,
        [
            "j/getoption decoration:rounding",
            "j/getoption animations:enabled",
            "j/getoption decoration:rounding",
            "j/getoption animations:enabled",
        ]
    );
}

#[test]
fn plain_reply_parsing_respects_unset_and_false_booleans() {
    assert_eq!(rounding("int: 10\nset: true\n"), 10.);
    assert_eq!(rounding("int: 10\nset: false\n"), CORNER_DEFAULT);
    assert_eq!(rounding("int: -4\nset: true\n"), CORNER_DEFAULT);
    assert!(!animating("bool: false\nset: true\n"));
    assert!(animating("bool: true\nset: true\n"));
    assert!(animating("unparseable text"));
}

#[test]
fn unset_session_publishes_unread_immediately_without_spawning_hyprctl() {
    let root = tests::Fixture::new();
    let marker = root.0.join("hyprctl-spawned");
    let command = poisoned_command(&root, &marker);
    let (send, updates) = mpsc::channel();
    let started = Instant::now();
    let service = Service::at(None, command, move |reading| send.send(reading).is_ok()).unwrap();
    let first = updates.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(first, UNREAD);
    assert!(started.elapsed() < Duration::from_millis(200));
    drop(service);
    assert!(
        !marker.exists(),
        "non-Hyprland startup must not spawn hyprctl"
    );
}

#[test]
fn wedged_query_socket_times_out_bounded_and_never_falls_back_to_hyprctl() {
    let root = tests::Fixture::new();
    let marker = root.0.join("hyprctl-spawned");
    let command = poisoned_command(&root, &marker);
    let event_sock = root.socket();
    let query_sock = query_socket(&event_sock);
    let _event_listener = UnixListener::bind(&event_sock).unwrap();
    let query_listener = UnixListener::bind(&query_sock).unwrap();
    let (release_send, release_recv) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let (_conn, _) = query_listener.accept().unwrap();
        let _ = release_recv.recv_timeout(Duration::from_secs(5));
    });

    let (send, updates) = mpsc::channel();
    let started = Instant::now();
    let service = Service::at_with_timeout(
        Some(event_sock),
        command,
        Duration::from_millis(60),
        move |reading| send.send(reading).is_ok(),
    )
    .unwrap();
    let reading = updates.recv_timeout(Duration::from_secs(2)).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(reading, UNREAD);
    assert!(
        elapsed >= Duration::from_millis(45) && elapsed < Duration::from_millis(1_000),
        "wedged socket must time out promptly, took {elapsed:?}"
    );
    drop(service);
    let _ = release_send.send(());
    holder.join().unwrap();
    assert!(
        !marker.exists(),
        "wedged compositor socket must not fall back to hyprctl"
    );
}

#[test]
fn direct_socket_query_is_faster_than_subprocess_spawn() {
    let root = tests::Fixture::new();
    root.answer(r#"{"option":"decoration:rounding","int":8,"set":true}"#);
    let command = root.command(0);
    let event_sock = root.socket();
    let query_sock = query_socket(&event_sock);
    let replies = Arc::new(Mutex::new((
        r#"{"option":"decoration:rounding","int":8,"set":true}"#.to_string(),
        r#"{"option":"animations:enabled","bool":true,"set":true}"#.to_string(),
    )));
    let stop = Arc::new(AtomicBool::new(false));
    let server = spawn_query_server(query_sock.clone(), replies, stop.clone());

    let mut sock_us = Vec::with_capacity(25);
    let mut proc_us = Vec::with_capacity(25);
    for _ in 0..25 {
        let t0 = Instant::now();
        let r = read_at(Some(&query_sock), &command, SOCKET_TIMEOUT);
        sock_us.push(t0.elapsed().as_micros() as u64);
        assert_eq!(r.corner, 8.);
        let t1 = Instant::now();
        let r2 = read_at(None, &command, SOCKET_TIMEOUT);
        proc_us.push(t1.elapsed().as_micros() as u64);
        assert_eq!(r2.corner, 8.);
    }
    let _ = stop_query_server(&query_sock, &stop, server);
    sock_us.sort_unstable();
    proc_us.sort_unstable();
    let sock_med = sock_us[sock_us.len() / 2];
    let proc_med = proc_us[proc_us.len() / 2];
    eprintln!(
        "bench_compositor_query: direct_socket_median_us={sock_med} subprocess_median_us={proc_med} speedup={:.1}x",
        proc_med as f64 / sock_med.max(1) as f64
    );
    assert!(
        sock_med < proc_med,
        "direct socket ({sock_med} us) should beat subprocess ({proc_med} us)"
    );
}
