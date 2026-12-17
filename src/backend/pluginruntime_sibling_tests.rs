use super::{reconcile_at, saved_settings, session_at, shutdown_at, Registry};
use crate::backend::{
    plugins::{find, installed, write},
    plugins_tests::{env, plugin},
    testdir::TestDir,
};
use flea::{
    jsondoc::{parse, Json},
    ui_logic_plugin_settings::{schema::Value, store},
};
use std::sync::Mutex;

#[test]
fn settings_from_disk_reach_other_hosts_and_their_next_spawn() {
    let dir = TestDir::new("plugin-settings-sibling-hosts");
    let env = env(&dir);
    let id = "example.siblings";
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
    plugin(&dir, &format!("config/flea/plugins/{id}"), id, &script);
    write(&env, &store::enable_patch(id, true)).unwrap();
    let first = Mutex::new(Registry {
        closed: false,
        live: None,
    });
    let second = Mutex::new(Registry {
        closed: false,
        live: None,
    });
    let found = find(&env, id).unwrap();
    let a = session_at(&first, &env, &found).unwrap();
    let b = session_at(&second, &env, &found).unwrap();
    a.ensure_ready().unwrap();
    b.ensure_ready().unwrap();
    let messages = || {
        std::fs::read_to_string(dir.join("messages"))
            .unwrap()
            .lines()
            .map(|line| parse(line).unwrap())
            .filter_map(|doc| {
                Some((
                    doc.get("op")?.as_str()?.to_owned(),
                    doc.get("settings")?.get("n")?.as_f64()? as u32,
                ))
            })
            .collect::<Vec<_>>()
    };
    let note = |op: &str, n| (op.to_owned(), n);
    assert_eq!(messages(), vec![note("hello", 3), note("hello", 3)]);

    write(&env, &store::setting_patch(id, "n", &Value::Int(7))).unwrap();
    reconcile_at(&second, &env, &installed(&env));
    assert_eq!(messages().last(), Some(&note("settings", 7)));
    assert_eq!(messages().len(), 3, "a refresh does not spawn another child");

    write(&env, &store::setting_patch(id, "n", &Value::Int(9))).unwrap();
    reconcile_at(&second, &env, &installed(&env));
    assert_eq!(messages().len(), 3, "an idle session stays idle");
    b.ensure_ready().unwrap();
    assert_eq!(messages().last(), Some(&note("hello", 9)));

    let found = find(&env, id).unwrap();
    let command = parse(r#"{"op":"run","action":"go","paths":[]}"#).unwrap();
    let reply = a
        .call_with_settings(Some(command), saved_settings(&found), &mut |_| {})
        .unwrap();
    assert_eq!(reply.message.get("op").and_then(Json::as_str), Some("done"));
    assert!(messages().ends_with(&[note("settings", 9), note("hello", 9)]));
    shutdown_at(&first);
    shutdown_at(&second);
}
