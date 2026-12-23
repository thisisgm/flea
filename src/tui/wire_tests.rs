use super::*;
use crate::tui::model::{Model, Row};
use std::path::PathBuf;
use std::time::Duration;
// How long a test waits, in milliseconds, for the wake socket to poll ready; the poll returns as soon as it does.
const WAKE_WAIT_MS: i32 = 5000;

fn oversized_then_reply(reply: &str) -> impl Read + '_ {
    use flea::backend_lines::MAX_LINE_BYTES;
    io::repeat(b'x')
        .take(MAX_LINE_BYTES as u64 + 1)
        .chain("\n".as_bytes())
        .chain(reply.as_bytes())
        .chain("\n".as_bytes())
}

#[test]
fn oversized_backend_reply_recovers_at_the_next_line() {
    let reply = r#"{"t":"listed","n":1}"#;
    let mut events = Vec::new();
    read_replies(oversized_then_reply(reply), |event| {
        events.push(event);
        true
    });
    assert_eq!(
        events,
        [
            Err(ReplyError::Oversized(
                "backend reply exceeded line limit".to_owned()
            )),
            Ok(jsondoc::parse(reply).unwrap())
        ]
    );
}

#[test]
fn large_menuaction_validate_reply_reaches_the_tui_intact() {
    let path = format!("/source/{}.txt", "x".repeat(240));
    let path_count = 70_000;
    let paths = format!(r#""{path}","#).repeat(path_count);
    let reply = format!(
        r#"{{"t":"menuaction","id":1,"op":"validate","ok":true,"action":"rename","paths":[{}],"dest":""}}"#,
        paths.trim_end_matches(',')
    );
    assert!(reply.len() > flea::backend_lines::MAX_LINE_BYTES);

    let mut events = Vec::new();
    read_replies(reply.as_bytes().chain(b"\n".as_slice()), |event| {
        events.push(event);
        true
    });

    assert_eq!(events.len(), 1);
    let json = events
        .pop()
        .unwrap()
        .expect("menuaction reply should parse");
    assert_eq!(text(&json, "t"), "menuaction");
    assert_eq!(count(&json, "id"), 1);
    assert_eq!(text(&json, "op"), "validate");
    assert!(flag(&json, "ok"));
    assert_eq!(text(&json, "action"), "rename");
    assert_eq!(json.get("dest").and_then(Json::as_str), Some(""));
    let received_paths = json.get("paths").and_then(Json::as_array).unwrap();
    assert_eq!(received_paths.len(), path_count);
    assert!(received_paths
        .iter()
        .all(|value| value.as_str() == Some(path.as_str())));
}

#[test]
fn event_loop_surfaces_oversized_reply_and_applies_the_next_reply() {
    let (mut wire, reader) = echo_wire();
    let (tx, events) = mpsc::channel();
    wire.events = events;
    let reply = r#"{"t":"rows","start":0,"rows":[{"n":"next.txt"}]}"#;
    read_replies(oversized_then_reply(reply), |event| tx.send(event).is_ok());
    let mut model = Model::new(PathBuf::from("/listing"), &Json::Null);
    model.total = 1;
    assert!(model.current_path().is_none());

    crate::tui::drain_wire_events(&mut model, &mut wire).unwrap();

    assert_eq!(
        model.error,
        "The backend reply is invalid: backend reply exceeded line limit"
    );
    assert_eq!(
        model.current_path(),
        Some(PathBuf::from("/listing/next.txt"))
    );
    finish(wire, reader);
}

#[test]
fn event_loop_returns_fatal_reply_error() {
    let (mut wire, reader) = echo_wire();
    let (tx, events) = mpsc::channel();
    wire.events = events;
    let message = "The file list stopped; restart Flea";
    tx.send(Err(ReplyError::Fatal(message.to_owned()))).unwrap();
    let mut model = Model::new(PathBuf::from("/listing"), &Json::Null);

    let error = crate::tui::drain_wire_events(&mut model, &mut wire).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(error.to_string(), message);
    finish(wire, reader);
}

#[test]
fn interrupted_read_preserves_a_partial_reply() {
    struct InterruptOnce(u8);

    impl Read for InterruptOnce {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let step = self.0;
            self.0 += 1;
            match step {
                0 => (&b"{\"t\":\"listed\","[..]).read(buffer),
                1 => Err(io::ErrorKind::Interrupted.into()),
                2 => (&b"\"n\":1}\n"[..]).read(buffer),
                3 => Ok(0),
                _ => panic!("read again after EOF"),
            }
        }
    }

    let mut input = InterruptOnce(0);
    let mut events = Vec::new();
    read_replies(&mut input, |event| {
        events.push(event);
        true
    });
    assert_eq!(input.0, 4);
    assert_eq!(
        events,
        [Ok(jsondoc::parse(r#"{"t":"listed","n":1}"#).unwrap())]
    );
}

#[test]
fn a_wake_the_reader_closed_leaves_the_poll() {
    let (mut wire, reader) = echo_wire();
    let (wake, ring) = UnixStream::pair().unwrap();
    wake.set_nonblocking(true).unwrap();
    (&ring).write_all(&[1, 1]).unwrap();
    wire.wake = Some(wake);
    wire.drain_wake();
    assert!(
        wire.wake_fd() >= 0,
        "an open wake stays polled after its bytes are read"
    );
    // A process another test forks holds a copy of the ring until it execs or exits, so the close shows only after the last copy goes.
    let forked = ring.try_clone().unwrap();
    // The reader thread's end goes away with it; a closed socket would poll ready on every call from then on.
    drop(ring);
    wire.drain_wake();
    assert!(
        wire.wake_fd() >= 0,
        "a ring a forked copy still holds is not closed yet"
    );
    drop(forked);
    // The main loop drains after its poll returns, so the test waits for the close the same way, bounded for a fork that lingers.
    let (stdin, _held) = UnixStream::pair().unwrap();
    crate::tui::terminal::wait_input(stdin.as_raw_fd(), wire.wake_fd(), WAKE_WAIT_MS).unwrap();
    wire.drain_wake();
    assert_eq!(wire.wake_fd(), -1);
    drop(wire);
    reader.join().unwrap();
}
// In-harness the backend is the test binary, which refuses --backend and exits; its stop is queued before the wake rings.
#[test]
fn backend_stop_is_queued_before_the_wake_rings() {
    let wire = Wire::start(None).unwrap();
    let (stdin, _held) = UnixStream::pair().unwrap();
    let before = std::time::Instant::now();
    assert!(
        !crate::tui::terminal::wait_input(stdin.as_raw_fd(), wire.wake_fd(), WAKE_WAIT_MS).unwrap()
    );
    assert!(
        before.elapsed() < Duration::from_millis(WAKE_WAIT_MS as u64),
        "the wake never rang after the backend exited"
    );
    let event = wire.events.try_recv();
    assert!(
        matches!(&event, Ok(Err(ReplyError::Fatal(error))) if error == "The file list stopped; restart Flea"),
        "a ringing wake had no stop queued: {:?}",
        event.map(|value| value.map(|_| ()))
    );
}
#[test]
fn hidden_reload_restores_cursor_after_the_older_window_reply() {
    let (mut wire, reader) = echo_wire();
    let next = |wire: &Wire| {
        wire.events
            .recv_timeout(Duration::from_secs(2))
            .expect("TUI did not request the expected listing window")
            .unwrap()
    };
    let row = |name: &str| Json::Obj(vec![("n".into(), word(name))]);
    let rows = |start, names: &[&str]| {
        Json::Obj(vec![
            ("t".into(), word("rows")),
            ("start".into(), number(start)),
            (
                "rows".into(),
                Json::Arr(names.iter().map(|name| row(name)).collect()),
            ),
        ])
    };
    let mut model = Model::new(PathBuf::from("/listing"), &Json::Null);
    model.total = 6;
    model.cursor = 3;
    // A reload of the same folder keeps its scroll, so the cursor row starts at the top of the view.
    model.top = 3;
    model.rows.insert(3, Row::parse(&row("charlie.txt"), &[]));
    model.open(model.path.clone(), &mut wire).unwrap();
    assert_eq!(text(&next(&wire), "c"), "list");
    // List emits listed plus rows(0); handling listed already queued window(3) and locate(charlie).
    model
        .receive(
            jsondoc::parse(r#"{"t":"listed","n":5}"#).unwrap(),
            &mut wire,
        )
        .unwrap();
    assert_eq!(text(&next(&wire), "c"), "peek");
    let older_window = next(&wire);
    assert_eq!(text(&older_window, "c"), "window");
    assert_eq!(count(&older_window, "start"), 3);
    let locate = next(&wire);
    assert_eq!(text(&locate, "c"), "locate");
    assert_eq!(text(&locate, "path"), "/listing/charlie.txt");
    let names = ["amber", "bronze", "charlie.txt", "delta.txt", "echo.txt"];
    model.receive(rows(0, &names), &mut wire).unwrap();
    let restored_window = next(&wire);
    assert_eq!(text(&restored_window, "c"), "window");
    assert_eq!(count(&restored_window, "start"), 2);
    assert_eq!(count(&restored_window, "count"), model.height);
    model.receive(rows(3, &names[3..]), &mut wire).unwrap();
    assert!(
        model.current_path().is_none(),
        "the older reply does not contain the restored cursor"
    );
    model
        .receive(
            jsondoc::parse(
                r#"{"t":"located","directory":"/listing","path":"/listing/charlie.txt","index":2}"#,
            )
            .unwrap(),
            &mut wire,
        )
        .unwrap();
    assert!(model.restore_path.is_none());
    model
        .receive(
            rows(count(&restored_window, "start"), &names[2..]),
            &mut wire,
        )
        .unwrap();
    assert_eq!((model.cursor, model.top), (2, 2));
    assert_eq!(
        model.current_path(),
        Some(PathBuf::from("/listing/charlie.txt"))
    );
    assert!(model.cursor < model.top + model.height);
    wire.send(vec![("c", word("quit"))]).unwrap();
    assert!(
        wire.child.wait().unwrap().success(),
        "TUI test wire child did not exit cleanly"
    );
    reader.join().unwrap();
    assert!(
        wire.events.try_recv().is_err(),
        "restoration queued an unexpected extra request"
    );
}
#[test]
fn the_backend_inherits_the_prefetch_only_when_one_waits() {
    let bare = backend_command(std::path::Path::new("flea"), None);
    assert!(
        bare.get_envs().next().is_none(),
        "a local start hands the backend no prefetch"
    );
    let found = crate::gvfsprefetch::Prefetch {
        dest: PathBuf::from("/run/flea/gvfs-1.list"),
        path: "/run/user/1000/gvfs/smb-share:server=x,share=y/dir".into(),
        start_ms: 1728000000000,
    };
    let cmd = backend_command(std::path::Path::new("flea"), Some(&found));
    let mut envs: Vec<(String, Option<String>)> = cmd
        .get_envs()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect();
    envs.sort();
    // Sample command: FLEA_GVFS_PATH, FLEA_GVFS_PREFETCH and FLEA_GVFS_START beside --backend.
    assert_eq!(
        envs,
        vec![
            (
                String::from(crate::gvfsprefetch::PATH_ENV),
                Some(String::from(
                    "/run/user/1000/gvfs/smb-share:server=x,share=y/dir"
                ))
            ),
            (
                String::from(crate::gvfsprefetch::PREFETCH_ENV),
                Some(String::from("/run/flea/gvfs-1.list"))
            ),
            (
                String::from(crate::gvfsprefetch::START_ENV),
                Some(String::from("1728000000000"))
            ),
        ]
    );
}

#[test]
fn backend_command_spawns_with_non_utf8_gvfs_prefetch_path() {
    use std::os::unix::ffi::OsStrExt as _;
    let raw_dir =
        std::ffi::OsStr::from_bytes(b"/run/user/1000/gvfs/smb-share:server=x,share=y/col\xff");
    let exact_wire = flea::bytename::path_text(std::path::Path::new(raw_dir)).into_owned();
    assert!(exact_wire.contains('\0'));
    let found = crate::gvfsprefetch::Prefetch {
        dest: PathBuf::from("/run/flea/gvfs-raw.list"),
        path: exact_wire,
        start_ms: 1728000000000,
    };
    let mut cmd = backend_command(&std::env::current_exe().unwrap(), Some(&found));
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("backend_command must decode NUL-bearing bytename before setting env");
    let _ = child.wait();
    let decoded = crate::gvfsprefetch::env_prefetch_from(|name| {
        cmd.get_envs()
            .find(|(k, _)| *k == std::ffi::OsStr::new(name))
            .and_then(|(_, v)| v.map(std::ffi::OsStr::to_os_string))
    })
    .expect("env_prefetch_from must round-trip raw non-UTF-8 GVFS env path");
    assert_eq!(decoded.path, found.path);
}
