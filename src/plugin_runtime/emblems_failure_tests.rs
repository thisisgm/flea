use super::{Config, Runtime};
use crate::backend::testdir::TestDir;
use crate::jsondoc::{self, Json};
use crate::ui_logic_plugin_settings::manifest;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn json(text: &str) -> Json {
    jsondoc::parse(text).unwrap()
}

fn emblem_config(dir: &TestDir, script: &str, sink: Option<super::EventSink>) -> Config {
    dir.script("run", script);
    let manifest = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.emblems","name":"Emblems","version":"1","author":"Flea","description":"Emblem failure test.","kinds":["emblems"],"entryPoints":{"run":"run"},"emblems":{}}"#,
        false,
    )
    .unwrap();
    Config {
        identity: String::new(),
        revision: String::new(),
        startup_lock: None,
        on_event: sink,
        folder: dir.path().to_owned(),
        manifest,
        hello: json(
            r#"{"op":"hello","protocolVersion":1,"flea":"0.6.1","language":"en","decimal":".","settings":{},"kinds":["emblems"]}"#,
        ),
        ready_timeout: Duration::from_secs(3),
        request_timeout: Duration::from_secs(10),
        idle_timeout: Duration::from_secs(30),
    }
}

fn wait_for_stopped(events: &Arc<Mutex<Vec<Json>>>) -> Json {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(ev) = events
            .lock()
            .unwrap()
            .iter()
            .find(|ev| ev.get("op").and_then(Json::as_str) == Some("stopped"))
            .cloned()
        {
            return ev;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!(
        "timed out waiting for stopped event; got {:?}",
        events.lock().unwrap()
    );
}

#[test]
fn idle_emblems_plugin_exit_publishes_stopped_event() {
    let dir = TestDir::new("plugin-emblems-idle-exit");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    let script = r#"#!/usr/bin/python3 -u
import json, sys, time

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        print(json.dumps({"op": "emblems", "emblems": {"/d/a": ["synced"]}}), flush=True)
        time.sleep(0.08)
        sys.exit(1)
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |msg| capture.lock().unwrap().push(msg))),
    ));
    let reply = runtime
        .request(json(r#"{"op":"emblems","paths":["/d/a"]}"#))
        .unwrap();
    assert_eq!(
        reply.message.get("op").and_then(Json::as_str),
        Some("emblems")
    );

    let stopped = wait_for_stopped(&received);
    assert_eq!(stopped.get("op").and_then(Json::as_str), Some("stopped"));
    assert!(
        stopped
            .get("error")
            .and_then(Json::as_str)
            .is_some_and(|e| !e.is_empty()),
        "stopped event must carry error detail"
    );
    assert!(runtime.failure().is_some());
    runtime.shutdown();
}

#[test]
fn idle_emblems_malformed_invalidation_publishes_stopped_event() {
    let dir = TestDir::new("plugin-emblems-idle-malformed");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    let script = r#"#!/usr/bin/python3 -u
import json, sys, threading, time

def emit_bad():
    time.sleep(0.08)
    print("{not-valid-json", flush=True)

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        print(json.dumps({"op": "emblems", "emblems": {"/d/a": ["synced"]}}), flush=True)
        threading.Thread(target=emit_bad, daemon=True).start()
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |msg| capture.lock().unwrap().push(msg))),
    ));
    let reply = runtime
        .request(json(r#"{"op":"emblems","paths":["/d/a"]}"#))
        .unwrap();
    assert_eq!(
        reply.message.get("op").and_then(Json::as_str),
        Some("emblems")
    );

    let stopped = wait_for_stopped(&received);
    assert_eq!(stopped.get("op").and_then(Json::as_str), Some("stopped"));
    assert!(runtime.failure().is_some());
    runtime.shutdown();
}

#[test]
fn emblems_plugin_exit_while_invalidations_are_throttled_publishes_stopped_event() {
    let dir = TestDir::new("plugin-emblems-throttled-exit");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    // A throttled worker does not read the pipe, so only the child's exit can report this stop.
    let script = r#"#!/usr/bin/python3 -u
import json, sys, time

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        for i in range(80):
            print(json.dumps({"op": "invalidate", "paths": [f"/d/f{i}"]}), flush=True)
        print(json.dumps({"op": "emblems", "emblems": {"/d/a": ["synced"]}}), flush=True)
        time.sleep(0.08)
        sys.exit(1)
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |msg| capture.lock().unwrap().push(msg))),
    ));
    runtime
        .request(json(r#"{"op":"emblems","paths":["/d/a"]}"#))
        .unwrap();

    let stopped = wait_for_stopped(&received);
    assert_eq!(
        stopped.get("error").and_then(Json::as_str),
        Some("plugin exited")
    );
    assert_eq!(runtime.failure().as_deref(), Some("plugin exited"));
    runtime.shutdown();
}
