use super::super::plugins::{record_start, write, Env};
use super::super::plugins_tests::{ask, code, env, get, plugin};
use super::super::testdir::TestDir;
use flea::jsondoc::{self, Json};
use flea::ui_logic_plugin_settings::{
    manifest::Invalid,
    schema::Value,
    store,
    wire::{Listing, Outcome},
};

const ID: &str = "example.settings-hook";

fn set(env: &Env, value: u8) -> (Option<Outcome>, Listing) {
    ask(
        env,
        &format!(
            r#"{{"c":"plugins","op":"set","id":2,"plugin":"{ID}","key":"n","value":{value}}}"#
        ),
    )
}

#[test]
fn plugin_settings_starts_an_idle_enabled_plugin_and_delivers_after_ready() {
    let dir = TestDir::new("plugin-settings-idle");
    let env = env(&dir);
    let source = format!(
        "#!/bin/sh\necho $$ >> '{0}/starts'\nwhile IFS= read -r line; do\nprintf '%s\\n' \"$line\" >> '{0}/messages'\ncase $line in\n*'\"op\":\"hello\"'*) echo '{{\"op\":\"ready\"}}';;\n*'\"op\":\"settings\"'*) echo '{{\"op\":\"done\"}}';;\n*) exit 1;;\nesac\ndone\n",
        dir.path().display(),
    );
    plugin(&dir, &format!("config/flea/plugins/{ID}"), ID, &source);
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

    let pid = super::running(&dir, "starts");
    let process = std::path::PathBuf::from(format!("/proc/{pid}"));
    assert!(
        process.exists(),
        "the new process remains supervised after delivery"
    );
    let (outcome, listing) = set(&env, 7);
    assert_eq!(code(outcome), "");
    assert!(get(&listing, ID).failure.is_none());
    assert_eq!(super::running(&dir, "starts"), pid);
    assert!(
        !process.exists(),
        "the previous live session stops after settings"
    );
    let received = std::fs::read_to_string(dir.join("messages")).unwrap();
    assert_eq!(received.lines().count(), 3);
    let updated = jsondoc::parse(received.lines().last().unwrap()).unwrap();
    assert_eq!(updated.get("op").and_then(Json::as_str), Some("settings"));
    assert_eq!(
        updated.get("settings").unwrap().get("n"),
        Some(&Json::Num("7".into()))
    );
    super::super::pluginruntime::stop(&env, ID);
}

#[test]
fn plugin_settings_skips_disabled_failed_and_previewer_only_plugins() {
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
        if case == "failed" {
            record_start(&id, Err(Invalid::new("start", "previous failure")));
        }
        let (outcome, listing) = ask(
            &env,
            &format!(r#"{{"c":"plugins","op":"set","id":2,"plugin":"{id}","key":"n","value":99}}"#),
        );
        record_start(&id, Ok(()));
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
}

#[test]
fn plugin_settings_keeps_saved_value_and_records_startup_timeout() {
    let dir = TestDir::new("plugin-settings-timeout");
    let mut env = env(&dir);
    env.ready_deadline = std::time::Duration::from_millis(150);
    let id = "example.settings-hook-timeout";
    plugin(
        &dir,
        &format!("config/flea/plugins/{id}"),
        id,
        &format!(
            "#!/bin/sh\necho $$ > '{}/pid'\ncat >/dev/null\n",
            dir.path().display()
        ),
    );
    write(&env, &store::enable_patch(id, true)).unwrap();
    let (outcome, listing) = ask(
        &env,
        &format!(r#"{{"c":"plugins","op":"set","id":2,"plugin":"{id}","key":"n","value":99}}"#),
    );
    record_start(id, Ok(()));
    assert_eq!(code(outcome), "");
    let found = get(&listing, id);
    assert_eq!(found.settings, [("n".into(), Value::Int(10))]);
    let failure = found.failure.as_ref().expect("timeout reported in listing");
    assert_eq!((failure.code, failure.detail.as_str()), ("start", "Tool"));
    let pid = super::running(&dir, "pid");
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
}
