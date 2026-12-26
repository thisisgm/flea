use super::{protocol, Config, Runtime};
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
        r#"{"schemaVersion":1,"id":"example.emblems","name":"Emblems","version":"1","author":"Flea","description":"Emblem test.","kinds":["emblems"],"entryPoints":{"run":"run"},"emblems":{}}"#,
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

#[test]
fn emblems_plugin_answers_batched_paths_and_emits_idle_invalidations() {
    let dir = TestDir::new("plugin-emblems-invalidate");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    let script = r#"#!/usr/bin/python3 -u
import json, sys, threading, time

def emit_later():
    time.sleep(0.12)
    print(json.dumps({"op": "invalidate", "paths": ["/tmp/demo.txt"]}), flush=True)

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        paths = msg.get("paths", [])
        out = {p: ["synced", "shared"] for p in paths}
        print(json.dumps({"op": "emblems", "emblems": out}), flush=True)
        threading.Thread(target=emit_later, daemon=True).start()
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |msg| {
            capture.lock().unwrap().push(msg);
        })),
    ));
    let reply = runtime
        .request(json(r#"{"op":"emblems","paths":["/tmp/demo.txt"]}"#))
        .unwrap();
    assert_eq!(
        reply.message.get("op").and_then(Json::as_str),
        Some("emblems")
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !received.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let events = received.lock().unwrap();
    assert_eq!(events.len(), 1, "expected idle invalidation notification");
    assert_eq!(
        protocol::invalidation(&events[0]),
        Ok(Some(vec!["/tmp/demo.txt".into()]))
    );
}

#[test]
fn emblems_timeout_is_tighter_than_ordinary_request_timeout() {
    let dir = TestDir::new("plugin-emblems-timeout");
    let script = "#!/bin/sh\nread hello\nprintf '%s\\n' '{\"op\":\"ready\"}'\nsleep 30\n";
    let mut cfg = emblem_config(&dir, script, None);
    cfg.request_timeout = Duration::from_secs(30);
    let runtime = Runtime::new(cfg);
    let started = Instant::now();
    let result = runtime.request(json(r#"{"op":"emblems","paths":["/tmp/a"]}"#));
    assert!(result.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "emblems query should time out near EMBLEM_TIMEOUT_SECONDS (3s), took {:?}",
        started.elapsed()
    );
}

#[test]
fn inline_invalidation_burst_does_not_fail_plugin_and_coalesces_trailing_refresh() {
    let dir = TestDir::new("plugin-emblems-inline-burst");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    let script = r#"#!/usr/bin/python3 -u
import json, sys

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        for i in range(80):
            print(json.dumps({"op": "invalidate", "paths": [f"/d/f{i}"]}), flush=True)
        print(json.dumps({"op": "emblems", "emblems": {}}), flush=True)
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |msg| capture.lock().unwrap().push(msg))),
    ));
    let reply = runtime
        .request(json(r#"{"op":"emblems","paths":["/d/f0"]}"#))
        .expect("inline invalidations must not fail the request");
    assert_eq!(
        reply.message.get("op").and_then(Json::as_str),
        Some("emblems")
    );
    assert_eq!(runtime.failure(), None);

    // Wait for the 1-second rate window to end so the coalesced full invalidation flushes.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if received.lock().unwrap().len() >= 65 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let events = received.lock().unwrap();
    assert_eq!(
        events.len(),
        65,
        "64 immediate + 1 coalesced trailing full refresh"
    );
    assert_eq!(protocol::invalidation(events.last().unwrap()), Ok(None));
    assert_eq!(runtime.failure(), None);
}

#[test]
fn idle_invalidation_burst_delivers_all_paths_and_flood_bounds_host_cpu() {
    let dir = TestDir::new("plugin-emblems-burst");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    let script = r#"#!/usr/bin/python3 -u
import json, sys, threading, time

def burst():
    time.sleep(0.1)
    for i in range(100):
        print(json.dumps({"op": "invalidate", "paths": [f"/d/f{i}"]}), flush=True)

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        print(json.dumps({"op": "emblems", "emblems": {}}), flush=True)
        threading.Thread(target=burst, daemon=True).start()
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |msg| capture.lock().unwrap().push(msg))),
    ));
    runtime
        .request(json(r#"{"op":"emblems","paths":["/d/f0"]}"#))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if received.lock().unwrap().len() >= 100 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let events = received.lock().unwrap();
    assert_eq!(
        events.len(),
        100,
        "all 100 burst paths must arrive without silent drops"
    );
    assert_eq!(
        protocol::invalidation(events.last().unwrap()),
        Ok(Some(vec!["/d/f99".into()]))
    );
    assert_eq!(runtime.failure(), None);
    drop(events);
    runtime.shutdown();

    // Flood test: stop polling child stdout while throttled so the pipe backpressures the child
    // instead of spinning host CPU draining discarded lines.
    let dir2 = TestDir::new("plugin-emblems-flood");
    let chunks_path = dir2.path().join("chunks");
    let count = Arc::new(Mutex::new(0usize));
    let c2 = count.clone();
    let flood = format!(
        r#"#!/usr/bin/python3 -u
import json, os, sys, threading

def spam():
    chunk = b'{{"op":"invalidate"}}\n' * 800
    n = 0
    while True:
        os.write(1, chunk)
        n += 1
        with open({chunks_path:?}, "w") as fh:
            fh.write(str(n))

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({{"op": "ready", "protocolVersion": 1}}), flush=True)
    elif msg.get("op") == "emblems":
        print(json.dumps({{"op": "emblems", "emblems": {{}}}}), flush=True)
        threading.Thread(target=spam, daemon=True).start()
"#
    );
    let rt2 = Runtime::new(emblem_config(
        &dir2,
        &flood,
        Some(Arc::new(move |_| *c2.lock().unwrap() += 1)),
    ));
    rt2.request(json(r#"{"op":"emblems","paths":["/d/f0"]}"#))
        .unwrap();
    std::thread::sleep(Duration::from_millis(2200));
    let delivered = *count.lock().unwrap();
    let chunks: usize = std::fs::read_to_string(&chunks_path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    assert!(delivered <= 256, "flood exceeded rate cap: {delivered}");
    assert!(
        chunks <= 16,
        "throttled pipe should backpressure the flooding child, wrote {chunks} 16 KiB chunks"
    );
    assert_eq!(rt2.failure(), None);
    rt2.shutdown();
}

#[test]
fn subscribed_emblems_session_outlives_idle_timeout_and_shuts_down_cleanly() {
    let dir = TestDir::new("plugin-emblems-stay-alive");
    let received: Arc<Mutex<Vec<Instant>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = received.clone();
    let script = r#"#!/usr/bin/python3 -u
import json, sys, threading, time

def tick():
    while True:
        time.sleep(0.15)
        print(json.dumps({"op": "invalidate"}), flush=True)

for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        print(json.dumps({"op": "emblems", "emblems": {}}), flush=True)
        threading.Thread(target=tick, daemon=True).start()
"#;
    let mut cfg = emblem_config(
        &dir,
        script,
        Some(Arc::new(move |_| {
            capture.lock().unwrap().push(Instant::now())
        })),
    );
    cfg.idle_timeout = Duration::from_millis(400);
    let runtime = Runtime::new(cfg);
    runtime
        .request(json(r#"{"op":"emblems","paths":["/d/f0"]}"#))
        .unwrap();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(1200));
    let events = received.lock().unwrap();
    assert!(
        events.len() >= 5,
        "live invalidations stopped early after idle_timeout: got {} events",
        events.len()
    );
    assert!(
        events.last().unwrap().duration_since(t0) > Duration::from_millis(700),
        "expected invalidations past 400ms idle_timeout"
    );
    assert_eq!(runtime.failure(), None);
    drop(events);
    runtime.shutdown();
}

#[test]
fn example_emblems_plugin_respects_64_kib_wire_cap_on_long_cyrillic_paths() {
    let dir = TestDir::new("plugin-emblems-cyrillic-cap");
    let script = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/plugins/emblems/plugin.py"
    ))
    .unwrap();
    let runtime = Runtime::new(emblem_config(&dir, &script, None));
    let base = "/home/me/Документы/Проекты/Отчеты за год";
    let paths: Vec<Json> = (0..200)
        .map(|i| {
            Json::Str(format!(
                "{base}/Квартальный отчет о продажах и закупках отдела номер {i:03}.txt"
            ))
        })
        .collect();
    let req = Json::Obj(vec![
        ("op".into(), Json::Str("emblems".into())),
        ("paths".into(), Json::Arr(paths)),
    ]);
    let reply = runtime
        .request(req)
        .expect("example plugin must fit within 64 KiB wire cap");
    assert_eq!(
        reply.message.get("op").and_then(Json::as_str),
        Some("emblems")
    );
    assert_eq!(runtime.failure(), None);
    let entries = reply
        .message
        .get("emblems")
        .and_then(Json::as_object)
        .unwrap();
    assert!(!entries.is_empty());
}

#[test]
fn inline_invalidation_flood_is_paced_at_5ms_per_8kib() {
    let dir = TestDir::new("plugin-emblems-inline-pace");
    let received: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&received);
    let script = r#"#!/usr/bin/env python3
import json, sys
pad = "/" + ("a" * 1000)
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "hello":
        print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
    elif msg.get("op") == "emblems":
        for _ in range(64):
            print(json.dumps({"op": "invalidate"}), flush=True)
        big = json.dumps({"op": "invalidate", "paths": [pad]})
        for _ in range(256):
            print(big, flush=True)
        print(json.dumps({"op": "emblems", "emblems": {}}), flush=True)
"#;
    let runtime = Runtime::new(emblem_config(
        &dir,
        script,
        Some(Arc::new(move |ev| capture.lock().unwrap().push(ev))),
    ));
    let t0 = Instant::now();
    let reply = runtime
        .request(json(r#"{"op":"emblems","paths":["/d/f0"]}"#))
        .expect("paced inline flood must still answer before timeout");
    let elapsed = t0.elapsed();
    assert_eq!(
        reply.message.get("op").and_then(Json::as_str),
        Some("emblems")
    );
    assert_eq!(runtime.failure(), None);
    assert_eq!(received.lock().unwrap().len(), 64);
    assert!(
        elapsed >= Duration::from_millis(120),
        "expected >=120ms pacing across 256 KiB discarded inline lines, got {elapsed:?}"
    );
    runtime.shutdown();
}
