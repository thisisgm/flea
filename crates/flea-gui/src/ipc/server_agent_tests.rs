use super::*;
use flea::ipc::{agent_wire as rpc, registry};
use flea::jsondoc::Json;
use std::io::{Read, Write};
use std::net::Shutdown;

const PING: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\",\"id\":1}\n";
const PONG: &str = "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"pong\"}\n";

fn connect(server: &Server) -> BufReader<UnixStream> {
    let stream = UnixStream::connect(server.path()).unwrap();
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).unwrap();
    stream.set_write_timeout(timeout).unwrap();
    BufReader::new(stream)
}

fn send(socket: &mut BufReader<UnixStream>, text: &str) {
    wire::write_line(socket.get_mut(), text).unwrap();
}

fn read(socket: &mut BufReader<UnixStream>) -> String {
    wire::read_line(socket, rpc::MAX_AGENT_REPLY_BYTES).unwrap()
}

fn code(text: &str) -> i32 {
    flea::jsondoc::parse(text)
        .unwrap()
        .get("error")
        .unwrap()
        .get("code")
        .and_then(Json::as_f64)
        .unwrap() as i32
}

fn assert_closed(socket: &mut BufReader<UnixStream>) {
    loop {
        match socket.read(&mut [0]) {
            Ok(0) => return,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => return,
            result => panic!("expected the peer to close, got {result:?}"),
        }
    }
}

fn wait_for_idle(server: &Server) {
    let receiver = server.agent_idle.clone();
    let (signal, idle) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = signal.send(receiver.recv_blocking());
    });
    idle.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert!(server.agents_idle());
}

fn next_event(events: &async_channel::Receiver<Event>, budget: Duration) -> Option<Event> {
    async_io::block_on(futures_lite::future::race(
        async { events.recv().await.ok() },
        async {
            async_io::Timer::after(budget).await;
            None
        },
    ))
}

#[test]
fn eight_persistent_agents_share_the_socket_with_all_legacy_slots() {
    let server = Server::bind(&tests::root()).unwrap();
    let mut agents = Vec::new();
    for _ in 0..agent::MAX_AGENT_CLIENTS {
        let mut socket = connect(&server);
        send(&mut socket, PING);
        assert_eq!(read(&mut socket), PONG);
        agents.push(socket);
    }
    assert!(!server.agents_idle());

    let mut ninth = connect(&server);
    send(&mut ninth, PING);
    assert_eq!(
        read(&mut ninth),
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32000,\"message\":\"Too many agent clients\"}}\n"
    );
    assert_closed(&mut ninth);
    assert!(server.agent_idle.is_empty());

    let mut show = connect(&server);
    send(&mut show, "{\"show\":true}\n");
    assert_eq!(
        wire::read_line(&mut show, wire::REPLY_LIMIT).unwrap(),
        registry::show().encode()
    );
    assert_closed(&mut show);

    let mut calls = Vec::new();
    let request = Request::Call {
        target: "flea".into(),
        function: "path".into(),
        arguments: vec!["a\n\"\\\u{e9}".into()],
    };
    for _ in 0..CLIENT_LIMIT {
        let mut legacy = connect(&server);
        send(&mut legacy, &request.encode());
        calls.push(legacy);
    }
    let events = server.events.clone();
    let answerer = thread::spawn(move || {
        for _ in 0..CLIENT_LIMIT {
            let Event::Call {
                request: received,
                answer,
            } = events.recv_blocking().unwrap()
            else {
                panic!("unexpected legacy event");
            };
            assert_eq!(received, request);
            answer
                .send(Answer {
                    reply: Reply::value("a\n\"\\\u{e9}"),
                    quit: false,
                })
                .unwrap();
        }
    });
    for mut legacy in calls {
        assert_eq!(
            read(&mut legacy),
            "{\"code\":0,\"stdout\":\"a\\n\\\"\\\\\u{e9}\\n\",\"stderr\":\"\"}\n"
        );
        assert_closed(&mut legacy);
    }
    answerer.join().unwrap();
    for socket in &mut agents {
        send(socket, PING);
        assert_eq!(read(socket), PONG);
    }

    drop(agents);
    wait_for_idle(&server);
    let mut reopened = connect(&server);
    send(&mut reopened, PING);
    assert_eq!(read(&mut reopened), PONG);
}

#[test]
fn pipelined_requests_keep_session_and_forward_hello_reply() {
    let server = Server::bind(&tests::root()).unwrap();
    let events = server.events.clone();
    let answerer = thread::spawn(move || {
        let mut disconnected = false;
        while let Ok(event) = events.recv_blocking() {
            match event {
                Event::AgentCall(req) => req.reply_from_browser_fixture(),
                Event::AgentDisconnect { .. } => {
                    disconnected = true;
                    break;
                }
                _ => {}
            }
        }
        disconnected
    });
    let mut socket = connect(&server);
    send(
        &mut socket,
        concat!(
            "{\"id\":\"hello\",\"method\":\"agent.hello\",\"jsonrpc\":\"2.0\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"agent.unknown\",\"id\":null}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\",\"id\":1}\n",
        ),
    );
    let hello = rpc::read_reply(&mut socket).unwrap();
    assert_eq!(hello.get("id").and_then(Json::as_str), Some("hello"));
    let info = hello.get("result").unwrap();
    assert_eq!(
        info.get("protocol").and_then(Json::as_str),
        Some("flea-agent")
    );
    assert_eq!(
        info.get("pid"),
        Some(&Json::Num(std::process::id().to_string()))
    );
    assert_eq!(code(&read(&mut socket)), rpc::METHOD_NOT_FOUND);
    assert_eq!(read(&mut socket), PONG);
    drop(socket);
    assert!(answerer.join().unwrap());
}

#[test]
fn engaged_disconnect_is_delivered_after_full_events_queue_drains() {
    let (socket, peer) = UnixStream::pair().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (requests, events) = async_channel::bounded(CLIENT_LIMIT);
    let fillers = requests.clone();
    let (done, finished) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let (clients, _idle) = Clients::new();
        let pending = ClientGuard::acquire(&clients.legacy, CLIENT_LIMIT).unwrap();
        let result = serve(
            peer,
            &requests,
            &crate::test_catalogs::english(),
            &clients,
            pending,
            &AtomicBool::new(false),
        );
        done.send(result).unwrap();
    });

    let mut socket = BufReader::new(socket);
    send(
        &mut socket,
        "{\"jsonrpc\":\"2.0\",\"method\":\"agent.hello\",\"id\":1}\n",
    );
    let call = next_event(&events, Duration::from_secs(5));
    let Some(Event::AgentCall(request)) = call else {
        panic!("expected agent hello");
    };
    let client_id = request.client_id;
    request.reply_from_browser_fixture();
    let reply = rpc::read_reply(&mut socket).unwrap();
    assert!(reply.get("result").is_some());

    for _ in 0..CLIENT_LIMIT {
        fillers.try_send(Event::Quit).unwrap();
    }
    assert_eq!(events.len(), CLIENT_LIMIT);
    assert!(events.is_full());
    drop(fillers);
    drop(socket);

    // The worker cannot finish until its disconnect has a free slot.
    let early_exit = finished.recv_timeout(Duration::from_millis(250));
    for _ in 0..CLIENT_LIMIT {
        assert!(matches!(events.try_recv(), Ok(Event::Quit)));
    }
    assert!(matches!(early_exit, Err(mpsc::RecvTimeoutError::Timeout)));
    finished
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(Event::AgentDisconnect { client_id: id }) if id == client_id
    ));
    worker.join().unwrap();
}

#[test]
fn malformed_and_oversized_frames_reply_and_close() {
    let server = Server::bind(&tests::root()).unwrap();
    let oversized = format!(
        "{{\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\",\"params\":[\"{}\"]}}\n",
        "x".repeat(rpc::MAX_AGENT_REQ_BYTES)
    );
    for (line, expected) in [
        ("{\"jsonrpc\":\"2.0\",\n", rpc::PARSE_ERROR),
        (
            "{\"jsonrpc\":\"1.0\",\"method\":\"agent.ping\"}\n",
            rpc::INVALID_REQUEST,
        ),
        (&oversized, rpc::INVALID_REQUEST),
    ] {
        let mut socket = connect(&server);
        send(&mut socket, line);
        assert_eq!(code(&read(&mut socket)), expected);
        assert_closed(&mut socket);
    }
    let mut socket = connect(&server);
    send(&mut socket, PING);
    assert_eq!(read(&mut socket), PONG);
    socket.get_mut().write_all(b"\xff\n").unwrap();
    assert_eq!(code(&read(&mut socket)), rpc::PARSE_ERROR);
    assert_closed(&mut socket);
}

#[test]
fn idle_session_releases_the_last_agent_slot() {
    let endpoint = Endpoint::bind(&tests::root()).unwrap();
    let timeout = Duration::from_millis(50);
    let server = Server::serve(endpoint, Clients::with_idle_timeout(timeout)).unwrap();
    let mut socket = connect(&server);
    send(&mut socket, PING);
    assert_eq!(read(&mut socket), PONG);
    assert_closed(&mut socket);
    wait_for_idle(&server);
}

#[test]
fn session_outlives_one_read_slice_and_then_closes_when_idle() {
    let endpoint = Endpoint::bind(&tests::root()).unwrap();
    let idle = CLIENT_TIMEOUT * 2;
    let server = Server::serve(endpoint, Clients::with_idle_timeout(idle)).unwrap();
    let mut socket = connect(&server);
    socket.get_ref().set_read_timeout(Some(idle * 2)).unwrap();
    send(&mut socket, PING);
    assert_eq!(read(&mut socket), PONG);
    // Pause past one read slice so the session survives only through the re-poll.
    thread::sleep(CLIENT_TIMEOUT + CLIENT_TIMEOUT / 4);
    send(&mut socket, PING);
    assert_eq!(read(&mut socket), PONG);
    let started = std::time::Instant::now();
    assert_closed(&mut socket);
    assert!(started.elapsed() > CLIENT_TIMEOUT);
    wait_for_idle(&server);
}

#[test]
fn partial_request_at_eof_replies_and_releases_the_last_agent_slot() {
    let server = Server::bind(&tests::root()).unwrap();
    let mut socket = connect(&server);
    send(&mut socket, PING);
    assert_eq!(read(&mut socket), PONG);
    send(&mut socket, "{\"jsonrpc\":\"2.0\"");
    socket.get_ref().shutdown(Shutdown::Write).unwrap();
    assert_eq!(code(&read(&mut socket)), rpc::PARSE_ERROR);
    assert_closed(&mut socket);
    wait_for_idle(&server);
}

#[test]
fn stalled_first_and_later_requests_close_without_a_reply() {
    let server = Server::bind(&tests::root()).unwrap();
    let mut later = connect(&server);
    send(&mut later, PING);
    assert_eq!(read(&mut later), PONG);
    let mut first = connect(&server);
    for socket in [&mut first, &mut later] {
        send(socket, "{\"jsonrpc\":\"2.0\"");
    }
    assert_closed(&mut first);
    assert_closed(&mut later);
    wait_for_idle(&server);
}

#[test]
fn write_half_closed_client_receives_pending_wait_reply() {
    let server = Server::bind(&tests::root()).expect("bind test socket");
    let mut socket = connect(&server);
    send(
        &mut socket,
        "{\"jsonrpc\":\"2.0\",\"method\":\"agent.wait\",\"id\":1,\"params\":{\"revision_gt\":0}}\n",
    );
    socket.get_ref().shutdown(Shutdown::Write).unwrap();

    let Some(Event::AgentCall(request)) = next_event(&server.events, Duration::from_secs(5)) else {
        panic!("expected the forwarded wait");
    };
    assert!(next_event(&server.events, agent::WAIT_POLL_SLICE * 2).is_none());
    request.answer.send(Ok(crate::visual::number(1))).unwrap();
    assert_eq!(
        rpc::read_reply(&mut socket).unwrap().get("result"),
        Some(&crate::visual::number(1))
    );
    assert_closed(&mut socket);
    wait_for_idle(&server);
}

#[test]
fn closing_during_long_wait_disconnects_and_releases_the_slot() {
    const PROMPT: Duration = Duration::from_millis(750);
    let server = Server::bind(&tests::root()).expect("bind test socket");
    let mut socket = connect(&server);
    send(
        &mut socket,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"agent.wait\",\"id\":1,\"params\":{{\"revision_gt\":0,\"timeout_ms\":{}}}}}\n",
            crate::agent::wait::MAX_TIMEOUT_MS,
        ),
    );

    let Some(Event::AgentCall(request)) = next_event(&server.events, PROMPT) else {
        panic!("expected a pending wait");
    };
    let started = std::time::Instant::now();
    drop(socket);
    assert!(matches!(
        next_event(&server.events, PROMPT),
        Some(Event::AgentDisconnect { client_id }) if client_id == request.client_id
    ));
    let idle = server.agent_idle.clone();
    assert!(async_io::block_on(futures_lite::future::race(
        async { idle.recv().await.is_ok() },
        async {
            async_io::Timer::after(PROMPT.saturating_sub(started.elapsed())).await;
            false
        },
    )));
    assert!(started.elapsed() < PROMPT);
    assert!(server.agents_idle());
}
