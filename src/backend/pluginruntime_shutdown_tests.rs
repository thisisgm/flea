use super::{session_at, shutdown_at, Registry};
use crate::backend::plugins_tests::{env, plugin};
use crate::backend::testdir::TestDir;
use flea::ui_logic_plugin_settings::store;
use std::sync::{mpsc, Arc, Mutex};

#[test]
fn plugin_runtime_shutdown_closes_registration_before_delayed_workers_can_start() {
    let dir = TestDir::new("plugin-shutdown-registration");
    let env = env(&dir);
    plugin(&dir, "config/flea/plugins/example.shutdown", "example.shutdown", &format!(
        "#!/bin/sh\necho $$ >> '{}/starts'\nread hello\necho '{{\"op\":\"ready\"}}'\ncat >/dev/null\n",
        dir.path().display()
    ));
    let found = crate::backend::plugins::find(&env, "example.shutdown").unwrap();
    let registry = Arc::new(Mutex::new(Registry {
        closed: false,
        live: None,
    }));
    let runtime = session_at(&registry, &env, &found).unwrap();
    runtime.ensure_ready().unwrap();
    let pid = std::fs::read_to_string(dir.join("starts")).unwrap();
    let (resume, delayed) = mpsc::channel();
    std::thread::scope(|scope| {
        let worker_registry = registry.clone();
        let env = &env;
        let found = &found;
        let worker = scope.spawn(move || {
            delayed.recv().unwrap();
            match session_at(&worker_registry, env, found) {
                Ok(runtime) => runtime.ensure_ready(),
                Err(error) => Err(error.detail),
            }
        });
        shutdown_at(&registry);
        assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists());
        resume.send(()).unwrap();
        assert_eq!(worker.join().unwrap().unwrap_err(), "plugin host stopped");
    });
    assert_eq!(std::fs::read_to_string(dir.join("starts")).unwrap(), pid);
}

#[test]
fn plugin_runtime_mixed_previewer_kind_keeps_other_declared_operations_available() {
    let dir = TestDir::new("plugin-mixed-previewer");
    let env = env(&dir);
    plugin(&dir, "config/flea/plugins/example.mixed", "example.mixed", "#!/bin/sh\nread hello\necho '{\"op\":\"ready\"}'\nwhile read request; do echo '{\"op\":\"done\"}'; done\n");
    dir.file("config/flea/plugins/example.mixed/manifest.json", r#"{"schemaVersion":1,"id":"example.mixed","name":"Mixed","version":"1","author":"Example","description":"Two kinds.","kinds":["menu-action","previewer"],"entryPoints":{"run":"bin/run"},"menuActions":[{"id":"go","label":"Go"}],"previewer":{"mime":["text/*"],"output":"text"}}"#);
    let mut found = crate::backend::plugins::find(&env, "example.mixed").unwrap();
    assert!(found.plugin.manifest.block("menu-action").is_some());
    assert!(found.plugin.manifest.block("previewer").is_some());
    let registry = Mutex::new(Registry {
        closed: false,
        live: None,
    });
    let runtime =
        session_at(&registry, &env, &found).unwrap_or_else(|error| panic!("{}", error.detail));
    let request = flea::jsondoc::parse(r#"{"op":"run","action":"go","paths":[]}"#).unwrap();
    let answer = runtime.request(request).unwrap();
    assert_eq!(
        answer
            .message
            .get("op")
            .and_then(flea::jsondoc::Json::as_str),
        Some("done")
    );
    found.plugin.manifest.kinds = vec!["previewer".into()];
    assert!(
        session_at(&registry, &env, &found).is_err(),
        "a previewer-only plugin must stay in the sandbox"
    );
    shutdown_at(&registry);
}

#[test]
fn plugin_runtime_a_stopped_session_is_replaced_on_the_next_request() {
    let dir = TestDir::new("plugin-stopped-replaced");
    let env = env(&dir);
    plugin(&dir, "config/flea/plugins/example.revive", "example.revive", "#!/bin/sh\nread hello\necho '{\"op\":\"ready\"}'\nwhile read request; do echo '{\"op\":\"done\"}'; done\n");
    let found = crate::backend::plugins::find(&env, "example.revive").unwrap();
    let registry = Mutex::new(Registry {
        closed: false,
        live: None,
    });
    let first = session_at(&registry, &env, &found).unwrap();
    first.ensure_ready().unwrap();
    // A worker timeout or a lost worker leaves the session in exactly this stopped state.
    first.shutdown();
    assert!(first.is_stopped());
    assert_eq!(first.ensure_ready().unwrap_err(), "plugin stopped");
    let second = session_at(&registry, &env, &found).unwrap();
    assert!(!second.is_stopped());
    second.ensure_ready().unwrap();
    shutdown_at(&registry);
}

#[test]
fn plugin_runtime_a_stopped_session_error_drops_it_and_keeps_a_live_replacement() {
    use std::time::{Duration, Instant};
    let dir = TestDir::new("plugin-stopped-error");
    let env = env(&dir);
    let id = "example.stopped-error";
    let script = format!(
        "#!/bin/sh\nread hello\necho '{{\"op\":\"ready\"}}'\nread request\necho got > '{}/got'\nsleep 5\n",
        dir.path().display()
    );
    plugin(&dir, &format!("config/flea/plugins/{id}"), id, &script);
    crate::backend::plugins::write(&env, &store::enable_patch(id, true)).unwrap();
    let found = crate::backend::plugins::find(&env, id).unwrap();
    let first = super::session(&env, &found).unwrap();
    first.ensure_ready().unwrap();
    let request = std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let message = flea::jsondoc::parse(r#"{"op":"run","action":"go","paths":[]}"#).unwrap();
            super::request_with_progress(&env, id, &message, &mut |_| {})
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dir.join("got").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(dir.join("got").exists(), "request reached the plugin");
        first.shutdown();
        worker.join().unwrap()
    });
    assert_eq!(request.unwrap_err().detail, "plugin stopped");
    let stopped = super::RUNNING.lock().unwrap_or_else(|p| p.into_inner());
    assert!(stopped
        .live
        .as_ref()
        .unwrap()
        .get(&super::key(&env, id))
        .is_none());
    drop(stopped);

    let dir = TestDir::new("plugin-stopped-replaced-live");
    let env = self::env(&dir);
    let id = "example.stopped-replaced";
    let script = format!(
        "#!/bin/sh\nread hello\necho '{{\"op\":\"ready\"}}'\nread request\necho got > '{}/got'\nsleep 5\n",
        dir.path().display()
    );
    plugin(&dir, &format!("config/flea/plugins/{id}"), id, &script);
    crate::backend::plugins::write(&env, &store::enable_patch(id, true)).unwrap();
    let found = crate::backend::plugins::find(&env, id).unwrap();
    let first = super::session(&env, &found).unwrap();
    first.ensure_ready().unwrap();
    let replacement = flea::plugin_runtime::Runtime::new(flea::plugin_runtime::Config {
        folder: found.folder.clone().unwrap(),
        manifest: found.plugin.manifest.clone(),
        hello: super::plugins::greeting(&env, &found.plugin.manifest),
        ready_timeout: env.ready_deadline,
        request_timeout: Duration::from_secs(30),
        idle_timeout: Duration::from_secs(30),
    });
    let request = std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let message = flea::jsondoc::parse(r#"{"op":"run","action":"go","paths":[]}"#).unwrap();
            super::request_with_progress(&env, id, &message, &mut |_| {})
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dir.join("got").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(dir.join("got").exists(), "request reached the plugin");
        super::RUNNING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .live
            .as_mut()
            .unwrap()
            .insert(super::key(&env, id), replacement.clone());
        first.shutdown();
        worker.join().unwrap()
    });
    assert_eq!(request.unwrap_err().detail, "plugin stopped");
    let kept = super::RUNNING.lock().unwrap_or_else(|p| p.into_inner());
    assert!(kept
        .live
        .as_ref()
        .unwrap()
        .contains_key(&super::key(&env, id)));
    drop(kept);
    assert!(!replacement.is_stopped());
    super::stop(&env, id);
}
