use super::{epoch, key, reconcile_at, request_with_progress, session, shutdown_at, stop, Registry};
use super::shutdown_tests::current_session;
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
    let second = Mutex::new(Registry::default());
    let found = find(&env, id).unwrap();
    let a = session(&env, &found, &mut epoch(&env, id)).unwrap();
    let b = current_session(&second, &env, &found).unwrap();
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
    let generation = super::generation(&second);
    let listing = installed(&env);
    let other = key(&env, "example.unrelated");
    assert!(second.lock().unwrap().stop(&other).is_none());
    reconcile_at(&second, &env, generation, &listing);
    assert_eq!(messages().last(), Some(&note("settings", 7)));
    assert_eq!(messages().len(), 3, "a refresh does not spawn another child");

    let generation = super::generation(&second);
    let stale_listing = installed(&env);
    write(&env, &store::setting_patch(id, "n", &Value::Int(9))).unwrap();
    reconcile_at(&second, &env, generation, &stale_listing);
    assert_eq!(messages().len(), 3, "an idle session stays idle");
    b.ensure_ready().unwrap();
    assert_eq!(messages().last(), Some(&note("hello", 9)));

    let command = parse(r#"{"op":"run","action":"go","paths":[],"settings":{"n":3}}"#).unwrap();
    let reply = request_with_progress(&env, id, &command, &mut |_| {});
    stop(&env, id);
    shutdown_at(&second);
    assert_eq!(
        reply.unwrap().message.get("op").and_then(Json::as_str),
        Some("done")
    );
    assert!(messages().ends_with(&[note("settings", 9), note("hello", 9), note("run", 9)]));
}

#[test]
fn pluginruntime_reconcile_keeps_bundled_settings_from_a_retired_override() {
    use crate::backend::plugins_tests::{ask, code, READY};
    use flea::ui_logic_plugin_settings::wire;

    let dir = TestDir::new("plugin-settings-retired-override");
    let mut env = env(&dir);
    let id = "example.settings-copy";
    env.bundled_dir = Some(dir.join("bundled"));
    plugin(&dir, "bundled/tool", id, READY);
    let script = format!(
        r#"#!/bin/sh
IFS= read -r hello
printf '%s\n' "$hello" >> '{0}/override-messages'
echo '{{"op":"ready"}}'
while IFS= read -r line; do
    printf '%s\n' "$line" >> '{0}/override-messages'
    echo '{{"op":"done"}}'
done
"#,
        dir.path().display(),
    );
    plugin(&dir, &format!("config/flea/plugins/{id}"), id, &script);
    write(&env, &store::enable_patch(id, true)).unwrap();
    let found = find(&env, id).unwrap();
    let second = Mutex::new(Registry::default());
    let runtime = current_session(&second, &env, &found).unwrap();
    runtime.ensure_ready().unwrap();
    let generation = super::generation(&second);
    let stale_listing = installed(&env);
    let log = dir.join("override-messages");
    let before = std::fs::read_to_string(&log).unwrap();

    let remove = wire::request_line(1, "remove", id, vec![
        ("expectedIdentity", Json::Str(found.plugin.identity.clone())),
    ]);
    assert_eq!(code(ask(&env, &remove).0), "");
    write(&env, &store::setting_patch(id, "n", &Value::Int(9))).unwrap();
    write(&env, &store::enable_patch(id, true)).unwrap();
    let replacement = find(&env, id).unwrap();
    assert_eq!(replacement.plugin.source, wire::Source::Bundled);
    assert_eq!(replacement.plugin.settings, [("n".into(), Value::Int(9))]);

    reconcile_at(&second, &env, generation, &stale_listing);
    let stale_call = runtime.call_with_settings(None, || super::saved_settings(&env, &found), &mut |_| {});
    assert_eq!(stale_call.unwrap_err(), super::checkout::COPY_CHANGED);
    shutdown_at(&second);
    let after = std::fs::read_to_string(&log).unwrap();
    let extra: Vec<_> = after
        .strip_prefix(&before)
        .expect("override log must keep its initial hello")
        .lines()
        .filter(|line| *line != r#"{"op":"cancel"}"#)
        .collect();
    assert!(
        extra.is_empty(),
        "retired override must receive no settings or run after reconcile: {extra:?}"
    );
}
