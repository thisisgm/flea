use super::super::pluginadd_tests::revisions::{AFTER_SETTINGS_FIND, BEFORE_START_RESULT};
use super::super::pluginruntime::{clear_start, epoch, record_start};
use super::super::plugins::{find, write, Env};
use super::super::plugins_tests::{ask, code, env, get, plugin};
use super::super::testdir::TestDir;
use flea::jsondoc::{self, Json};
use flea::ui_logic_plugin_settings::{
    manifest::Invalid,
    schema::Value,
    store,
    wire::{Listing, Outcome},
};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

const ID: &str = "example.settings-hook";

fn set(env: &Env, value: u8) -> (Option<Outcome>, Listing) {
    ask(
        env,
        &format!(
            r#"{{"c":"plugins","op":"set","id":2,"plugin":"{ID}","key":"n","value":{value}}}"#
        ),
    )
}

fn settings_plugin(dir: &TestDir) -> PathBuf {
    let source = format!(
        "#!/bin/sh\necho $$ >> '{0}/starts'\nwhile IFS= read -r line; do\nprintf '%s\\n' \"$line\" >> '{0}/messages'\ncase $line in\n*'\"op\":\"hello\"'*) echo '{{\"op\":\"ready\"}}';;\n*'\"op\":\"settings\"'*|*'\"op\":\"run\"'*) echo '{{\"op\":\"done\"}}';;\n*) exit 1;;\nesac\ndone\n",
        dir.path().display(),
    );
    let folder = plugin(dir, &format!("config/flea/plugins/{ID}"), ID, &source);
    folder.join("bin/run")
}

fn run(env: &Env) {
    let lines = super::super::plugins::handle(
        &format!(
            r#"{{"c":"plugins","op":"runtime","id":3,"plugin":"{ID}","request":{{"op":"run","action":"go","paths":[]}}}}"#
        ),
        env,
    );
    let reply = jsondoc::parse(&lines[0]).unwrap();
    assert_eq!(
        reply.get("ok").and_then(Json::as_bool),
        Some(true),
        "{reply:?}"
    );
}

fn latest_hello_setting(dir: &TestDir) -> Json {
    let received = fs::read_to_string(dir.join("messages")).unwrap();
    let hello = received
        .lines()
        .rev()
        .map(|line| jsondoc::parse(line).unwrap())
        .find(|message| message.get("op").and_then(Json::as_str) == Some("hello"))
        .unwrap();
    hello.get("settings").unwrap().get("n").unwrap().clone()
}

#[test]
fn plugin_settings_starts_an_idle_enabled_plugin_and_delivers_after_ready() {
    let dir = TestDir::new("plugin-settings-idle");
    let env = env(&dir);
    settings_plugin(&dir);
    write(&env, &store::enable_patch(ID, true)).unwrap();

    let (outcome, listing) = set(&env, 99);
    assert_eq!(code(outcome), "");
    assert!(get(&listing, ID).failure.is_none());
    let received = std::fs::read_to_string(dir.join("messages"))
        .expect("the idle plugin received hello and settings before op:set answered");
    let messages: Vec<_> = received
        .lines()
        .map(|line| jsondoc::parse(line).unwrap())
        .collect();
    assert_eq!(messages.len(), 2);
    for (message, op) in messages.iter().zip(["hello", "settings"]) {
        assert_eq!(message.get("op").and_then(Json::as_str), Some(op));
        assert_eq!(
            message.get("settings").unwrap().get("n"),
            Some(&Json::Num("10".into()))
        );
    }

    let pid = super::pid(&dir, "starts");
    let process = std::path::PathBuf::from(format!("/proc/{pid}"));
    assert!(
        process.exists(),
        "the new process remains supervised after delivery"
    );
    let (outcome, listing) = set(&env, 7);
    assert_eq!(code(outcome), "");
    assert!(get(&listing, ID).failure.is_none());
    assert_eq!(super::pid(&dir, "starts"), pid);
    assert!(
        !process.exists(),
        "the previous live session stops after settings"
    );
    let received = std::fs::read_to_string(dir.join("messages")).unwrap();
    // The retired child may read the best-effort cancel before its group is killed.
    let received: Vec<_> = received
        .lines()
        .filter(|line| !line.contains("\"op\":\"cancel\""))
        .collect();
    assert_eq!(received.len(), 3);
    let updated = jsondoc::parse(received.last().unwrap()).unwrap();
    assert_eq!(updated.get("op").and_then(Json::as_str), Some("settings"));
    assert_eq!(
        updated.get("settings").unwrap().get("n"),
        Some(&Json::Num("7".into()))
    );
    run(&env);
    super::super::pluginruntime::stop(&env, ID);
    assert_eq!(latest_hello_setting(&dir), Json::Num("7".into()));
}

#[test]
fn plugin_settings_reaches_live_worker_after_successful_hello_is_recorded() {
    let dir = TestDir::new("plugin-settings-after-hello");
    let env = env(&dir);
    settings_plugin(&dir);

    let (hello_ready, after_hello) = mpsc::channel();
    let (record_hello, before_record) = mpsc::channel();
    let (found, after_find) = mpsc::channel();
    let (deliver, before_delivery) = mpsc::channel();
    let timeout = Duration::from_secs(10);
    let (enabled, (updated, listing), pid) = std::thread::scope(|scope| {
        let env = &env;
        let enable = scope.spawn(move || {
            BEFORE_START_RESULT.set(Some(Box::new(move || {
                hello_ready.send(()).unwrap();
                before_record.recv_timeout(timeout).unwrap();
            })));
            ask(
                env,
                &format!(r#"{{"c":"plugins","op":"enable","id":1,"plugin":"{ID}"}}"#),
            )
        });
        after_hello.recv_timeout(timeout).unwrap();
        assert_eq!(latest_hello_setting(&dir), Json::Num("3".into()));
        let pid = super::pid(&dir, "starts");
        let setting = scope.spawn(move || {
            AFTER_SETTINGS_FIND.set(Some(Box::new(move || {
                found.send(()).unwrap();
                before_delivery.recv_timeout(timeout).unwrap();
            })));
            set(env, 7)
        });
        after_find.recv_timeout(timeout).unwrap();
        record_hello.send(()).unwrap();
        let enabled = enable.join();
        deliver.send(()).unwrap();
        (enabled.unwrap().0, setting.join().unwrap(), pid)
    });

    let retired = !PathBuf::from(format!("/proc/{pid}")).exists();
    super::super::pluginruntime::stop(&env, ID);
    assert_eq!(code(enabled), "");
    assert_eq!(code(updated), "");
    assert_eq!(get(&listing, ID).settings, [("n".into(), Value::Int(7))]);
    let received = fs::read_to_string(dir.join("messages")).unwrap();
    let settings: Vec<_> = received
        .lines()
        .map(|line| jsondoc::parse(line).unwrap())
        .filter(|message| message.get("op").and_then(Json::as_str) == Some("settings"))
        .collect();
    assert_eq!(settings.len(), 1, "settings messages: {received}");
    assert_eq!(
        settings[0].get("settings").unwrap().get("n"),
        Some(&Json::Num("7".into())),
    );
    assert_eq!(super::pid(&dir, "starts"), pid);
    assert!(retired, "original worker must retire before set returns");
}

#[test]
fn plugin_settings_evicts_a_live_runtime_when_its_entry_loses_execute_permission() {
    let dir = TestDir::new("plugin-settings-entry");
    let env = env(&dir);
    let entry = settings_plugin(&dir);
    write(&env, &store::enable_patch(ID, true)).unwrap();
    run(&env);
    assert_eq!(latest_hello_setting(&dir), Json::Num("3".into()));

    let permissions = fs::metadata(&entry).unwrap().permissions();
    fs::set_permissions(
        &entry,
        fs::Permissions::from_mode(permissions.mode() & !0o111),
    )
    .unwrap();
    let (outcome, listing) = set(&env, 7);
    assert_eq!(code(outcome), "");
    let found = get(&listing, ID);
    assert_eq!(found.failure.as_ref().map(|error| error.code), Some("exec"));
    assert_eq!(found.settings, [("n".into(), Value::Int(7))]);

    fs::set_permissions(&entry, permissions).unwrap();
    run(&env);
    super::super::pluginruntime::stop(&env, ID);
    assert_eq!(latest_hello_setting(&dir), Json::Num("7".into()));
}

#[test]
fn plugin_settings_skips_disabled_failed_builtin_and_previewer_only_plugins() {
    for case in ["disabled", "failed", "previewer"] {
        let dir = TestDir::new("plugin-settings-excluded");
        let env = env(&dir);
        let id = format!("{ID}-{case}");
        let folder = format!("config/flea/plugins/{id}");
        plugin(
            &dir,
            &folder,
            &id,
            &format!(
                "#!/bin/sh\necho started > '{}/started'\n",
                dir.path().display()
            ),
        );
        if case == "previewer" {
            let manifest = dir.join(&format!("{folder}/manifest.json"));
            let text = std::fs::read_to_string(&manifest).unwrap();
            dir.file(
                &format!("{folder}/manifest.json"),
                &text.replace(
                    r#""kinds":["menu-action"],"entryPoints":{"run":"bin/run"},"menuActions":[{"id":"go","label":"Go"}]"#,
                    r#""kinds":["previewer"],"entryPoints":{"run":"bin/run"},"previewer":{"mime":["text/*"],"output":"text"}"#,
                ),
            );
        }
        write(&env, &store::enable_patch(&id, case != "disabled")).unwrap();
        let original = find(&env, &id).unwrap();
        if case == "failed" {
            record_start(
                &env,
                &original,
                epoch(&env, &id),
                Err(Invalid::new("start", "previous failure")),
            );
        }
        let (outcome, listing) = ask(
            &env,
            &format!(r#"{{"c":"plugins","op":"set","id":2,"plugin":"{id}","key":"n","value":99}}"#),
        );
        clear_start(&env, &id);
        assert_eq!(code(outcome), "", "{case}");
        let found = get(&listing, &id);
        assert_eq!(found.enabled, case != "disabled", "{case}");
        assert_eq!(found.settings, [("n".into(), Value::Int(10))], "{case}");
        assert_eq!(
            found.failure.as_ref().map(|error| error.detail.as_str()),
            (case == "failed").then_some("previous failure"),
            "{case}"
        );
        assert!(!dir.join("started").exists(), "{case}");
    }

    let dir = TestDir::new("plugin-settings-builtin");
    let env = env(&dir);
    write(&env, &store::enable_patch("flea.shelf", true)).unwrap();
    let (outcome, listing) = ask(
        &env,
        r#"{"c":"plugins","op":"set","id":2,"plugin":"flea.shelf","key":"rail","value":"left"}"#,
    );
    assert_eq!(code(outcome), "");
    let shelf = get(&listing, "flea.shelf");
    assert!(shelf.enabled);
    assert!(shelf.failure.is_none());
    assert_eq!(shelf.shelf.as_ref().unwrap().rail, "left");
}

#[test]
fn plugin_settings_keeps_saved_value_and_records_startup_timeout() {
    let dir = TestDir::new("plugin-settings-timeout");
    let mut env = env(&dir);
    env.ready_deadline = Duration::from_millis(400);
    let id = "example.settings-hook-timeout";
    // Descriptor 3 keeps the reply pipe open, so the host meets its deadline and not an early close.
    plugin(
        &dir,
        &format!("config/flea/plugins/{id}"),
        id,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$$\" > '{0}/pid.tmp' && mv '{0}/pid.tmp' '{0}/pid'\nexec cat 3>&1 >/dev/null\n",
            dir.path().display()
        ),
    );
    write(&env, &store::enable_patch(id, true)).unwrap();
    let before = epoch(&env, id);
    let line =
        format!(r#"{{"c":"plugins","op":"set","id":2,"plugin":"{id}","key":"n","value":99}}"#);
    let (mut outcome, mut listing) = ask(&env, &line);
    // A starved child can meet its deadline before it publishes the pid, so the next one gets longer.
    while !dir.join("pid").exists() && env.ready_deadline < Duration::from_secs(10) {
        clear_start(&env, id);
        env.ready_deadline *= 2;
        (outcome, listing) = ask(&env, &line);
    }
    assert_eq!(code(outcome), "");
    let found = get(&listing, id);
    assert_eq!(found.settings, [("n".into(), Value::Int(10))]);
    let failure = found.failure.as_ref().expect("timeout reported in listing");
    assert_eq!((failure.code, failure.detail.as_str()), ("start", "Tool"));
    let failed = epoch(&env, id);
    assert!(failed > before);
    let (_, repeated) = ask(&env, r#"{"c":"plugins","op":"list","id":3}"#);
    assert_eq!(get(&repeated, id).failure.as_ref(), Some(failure));
    assert_eq!(epoch(&env, id), failed);
    let cleared = clear_start(&env, id);
    assert!(cleared > failed);
    assert_eq!(clear_start(&env, id), cleared);
    // A hello timeout kills and reaps the child before the set request answers.
    let pid = super::pid(&dir, "pid");
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
}
