use super::*;
use crate::backend::testdir::TestDir;
use crate::jsondoc::parse;
use crate::plugin_runtime::tests::config;

#[test]
fn queued_cancellation_reports_stopped_and_unexpected_disconnect_remains_a_failure() {
    for (cancelled, expected) in [
        (true, "plugin stopped"),
        (false, "plugin worker disconnected"),
    ] {
        let (requests, receive) = mpsc::sync_channel::<Message>(1);
        let stop = Arc::new(Stop::new());
        let cancelled_stop = stop.clone();
        let worker = thread::spawn(move || {
            let call = receive.recv().unwrap();
            if cancelled {
                cancelled_stop.set();
            }
            drop(call);
        });
        let runtime = Runtime(Arc::new(Inner {
            folder: Default::default(),
            identity: String::new(),
            revision: String::new(),
            requests,
            wake: Arc::new(WakeBell::new()),
            stop,
            settings_gen: AtomicU64::new(0),
            busy: AtomicBool::new(false),
            failure: Arc::new(Mutex::new(None)),
            pending_settings: Arc::new(Mutex::new(None)),
            worker: Mutex::new(Some(worker)),
            timeout: Duration::from_secs(1),
        }));
        assert_eq!(runtime.ensure_ready().unwrap_err(), expected);
    }
}

#[test]
fn a_busy_worker_is_woken_once_for_the_latest_settings() {
    let (requests, receive) = mpsc::sync_channel(1);
    let pending_settings = Arc::new(Mutex::new(None));
    let runtime = Runtime(Arc::new(Inner {
        folder: Default::default(),
        identity: String::new(),
        revision: String::new(),
        requests,
        wake: Arc::new(WakeBell::new()),
        settings_gen: AtomicU64::new(0),
        stop: Arc::new(Stop::new()),
        busy: AtomicBool::new(true),
        failure: Arc::new(Mutex::new(None)),
        pending_settings: pending_settings.clone(),
        worker: Mutex::new(None),
        timeout: Duration::from_secs(1),
    }));
    let settings = |value| Json::Obj(vec![("receiving".into(), Json::Bool(value))]);
    runtime.refresh_settings(|| Ok(settings(false))).unwrap();
    runtime.refresh_settings(|| Ok(settings(true))).unwrap();
    assert!(matches!(receive.try_recv(), Ok(Message::Wake)));
    assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
    assert_eq!(
        pending_settings.lock().unwrap().take(),
        Some((2, settings(true)))
    );
}

#[test]
fn a_wake_applied_before_an_older_call_keeps_the_newer_settings() {
    let dir = TestDir::new("plugin-settings-call-order");
    let script = format!(
        r#"#!/bin/sh
IFS= read -r hello
printf '%s\n' "$hello" >> '{0}/messages'
echo '{{"op":"ready"}}'
while IFS= read -r line; do
    printf '%s\n' "$line" >> '{0}/messages'
    echo '{{"op":"done"}}'
done
"#,
        dir.path().display(),
    );
    let runtime = Runtime::new(config(&dir, &script));
    let (greeting, generation) = runtime
        .begin_call(|| {
            Ok(Greeting::Sync {
                settings: parse(r#"{"n":3}"#).unwrap(),
                refresh_only: false,
            })
        })
        .unwrap()
        .unwrap();
    // Queue Wake while the older call owns busy, but before it has entered the request channel.
    runtime.refresh_settings(|| parse(r#"{"n":9}"#)).unwrap();
    let run = parse(r#"{"op":"run","action":"run","paths":[],"settings":{"n":3}}"#).unwrap();
    runtime
        .finish_call(Some(run), greeting, generation, &mut |_| {})
        .unwrap();
    runtime.ensure_ready().unwrap();

    let messages = std::fs::read_to_string(dir.join("messages")).unwrap();
    let recorded: Vec<_> = messages
        .lines()
        .map(|line| {
            let doc = parse(line).unwrap();
            (
                doc.get("op").and_then(Json::as_str).unwrap().to_owned(),
                doc.get("settings")
                    .and_then(|settings| settings.get("n"))
                    .and_then(Json::as_f64)
                    .unwrap(),
            )
        })
        .collect();
    assert_eq!(
        recorded,
        [(String::from("hello"), 9.), (String::from("run"), 9.)]
    );
}

#[test]
fn a_synchronized_call_has_time_for_the_settings_and_operation_exchanges() {
    let dir = TestDir::new("plugin-settings-sync-timeout");
    let script = r#"#!/bin/sh
IFS= read -r hello
echo '{"op":"ready"}'
while IFS= read -r line; do
    sleep 3.5
    echo '{"op":"done"}'
done
"#;
    let mut config = config(&dir, script);
    config.ready_timeout = Duration::from_secs(1);
    config.request_timeout = Duration::from_secs(4);
    let runtime = Runtime::new(config);
    runtime.ensure_ready().unwrap();
    let run = parse(r#"{"op":"run","action":"run","paths":[]}"#).unwrap();
    let started = Instant::now();
    runtime
        .call_with_settings(Some(run), || parse(r#"{"n":9}"#), &mut |_| {})
        .unwrap();
    assert!(started.elapsed() > runtime.0.timeout);
}

#[test]
fn streaming_progress_outlives_both_initial_deadlines_and_keeps_only_the_latest() {
    let dir = TestDir::new("plugin-heartbeats");
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read request
i=0
while [ "$i" -lt 3600 ]; do
    printf '{"op":"progress","done":%d,"total":3600}\n' "$i"
    i=$((i + 1))
    if [ $((i % 300)) -eq 0 ]; then sleep 0.3; fi
done
echo '{"op":"done"}'
"#;
    let mut config = config(&dir, script);
    config.ready_timeout = Duration::from_secs(1);
    config.request_timeout = Duration::from_millis(750);
    let runtime = Runtime::new(config);
    let mut frames = 0;
    let run = parse(r#"{"op":"run","action":"run","paths":[]}"#).unwrap();
    let reply = runtime.request_stream(run, &mut |_| frames += 1).unwrap();
    assert_eq!(frames, 3600);
    assert_eq!(reply.progress.len(), 1);
    assert_eq!(
        reply.progress[0].get("done").and_then(Json::as_f64),
        Some(3599.0)
    );
}

#[test]
fn a_partial_frame_after_valid_progress_cannot_keep_a_transfer_alive() {
    let dir = TestDir::new("plugin-stall");
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read request
echo '{"op":"progress","done":0,"total":1}'
while :; do printf ' '; sleep 0.05; done
"#;
    let mut config = config(&dir, script);
    config.request_timeout = Duration::from_millis(300);
    let runtime = Runtime::new(config);
    let run = parse(r#"{"op":"run","action":"run","paths":[]}"#).unwrap();
    assert_eq!(runtime.request(run).unwrap_err(), "plugin timed out");
}

#[test]
fn fractional_progress_fails_before_streaming() {
    let dir = TestDir::new("plugin-fractional-progress");
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read request
echo '{"op":"progress","done":1.0000000000000001,"total":1}'
echo '{"op":"done"}'
read next
"#;
    let runtime = Runtime::new(config(&dir, script));
    let run = parse(r#"{"op":"run","action":"run","paths":[]}"#).unwrap();
    let mut frames = 0;
    let result = runtime.request_stream(run, &mut |_| frames += 1);
    assert_eq!(frames, 0);
    assert_eq!(result.unwrap_err(), "invalid plugin progress");
}
