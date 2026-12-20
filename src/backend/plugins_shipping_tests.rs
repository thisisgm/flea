use super::{ask, code, env, get, plugin, READY};
use crate::backend::testdir::TestDir;
use flea::i18n::{I18n, Paths};
use flea::ui_logic_plugin_settings::pages::{list_rows, Row};
use flea::ui_logic_plugin_settings::schema::Value;
use flea::ui_logic_plugin_settings::store;
use flea::ui_logic_plugin_settings::wire::{self, Source};
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

#[test]
fn shipped_plugins_have_unique_ids_and_display_names() {
    let dir = TestDir::new("shipped-plugins");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let bundled = dir.join("bundled");
    assert!(Command::new("sh")
        .arg(repo.join("packaging/install-bundled-plugins.sh"))
        .arg(repo.join("examples/plugins"))
        .arg(&bundled)
        .status()
        .unwrap()
        .success());

    let mut env = env(&dir);
    env.bundled_dir = Some(bundled.clone());
    let (_, listing) = ask(&env, r#"{"c":"plugins","op":"list","id":1}"#);
    let builtins = listing
        .plugins
        .iter()
        .filter(|p| p.source == Source::Builtin)
        .count();
    assert_eq!(builtins, 6);
    // A duplicate ID can be hidden by discovery, so count the staged entries too.
    assert_eq!(fs::read_dir(bundled).unwrap().count(), 10);
    assert_eq!(listing.plugins.len(), 16);

    let i18n = I18n::load(Paths {
        omarchy: dir.join("omarchy"),
        language_file: dir.join("language"),
        catalogs: Vec::new(),
    });
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for row in list_rows(&listing.plugins, &i18n) {
        if let Row::Plugin { id, name, .. } = row {
            assert!(ids.insert(id.clone()), "duplicate plugin ID: {id}");
            assert!(
                names.insert(name.to_lowercase()),
                "duplicate plugin name: {name}"
            );
        }
    }
    assert_eq!(ids.len(), 16);
}

#[test]
fn user_plugin_overrides_a_bundled_manifest_id_and_removal_reveals_the_bundled_copy() {
    let dir = TestDir::new("bundled-override");
    let mut env = env(&dir);
    env.bundled_dir = Some(dir.join("bundled"));
    let id = "example.bundled-override";
    let bundled = plugin(&dir, "bundled/tool", id, READY);
    let user = plugin(&dir, "local/tool", id, READY);
    let set = format!(
        r#"{{"c":"plugins","op":"set","id":2,"plugin":"{id}","key":"n","value":8}}"#
    );
    assert_eq!(code(ask(&env, &set).0), "");
    let enable = format!(r#"{{"c":"plugins","op":"enable","id":1,"plugin":"{id}"}}"#);
    let (done, listing) = ask(&env, &enable);
    assert_eq!(code(done), "");
    assert!(get(&listing, id).enabled);
    let add = format!(r#"{{"c":"plugins","op":"add","id":1,"source":"{}"}}"#, user.display());
    let (done, listing) = ask(&env, &add);
    assert_eq!(code(done), "");
    assert_eq!(listing.plugins.iter().filter(|p| p.manifest.id == id).count(), 1);
    let installed = get(&listing, id);
    assert!(!installed.enabled);
    assert_eq!(
        installed.settings,
        [("n".into(), flea::ui_logic_plugin_settings::schema::Value::Int(3))]
    );
    assert_eq!(installed.source, Source::Folder(user.display().to_string()));
    assert_eq!(crate::backend::plugins::find(&env, id).unwrap().folder, Some(env.dir.join(id)));
    let (done, _) = ask(&env, &add);
    assert_eq!(code(done), "exists");
    let remove = format!(r#"{{"c":"plugins","op":"remove","id":2,"plugin":"{id}"}}"#);
    let (done, listing) = ask(&env, &remove);
    assert_eq!(code(done), "");
    assert_eq!(get(&listing, id).source, Source::Bundled);
    assert_eq!(crate::backend::plugins::find(&env, id).unwrap().folder, Some(bundled));
}

const REMOVE_ID: &str = "example.remove-override";

fn enabled_override(dir: &TestDir) -> super::super::plugins::Env {
    let mut env = env(dir);
    env.bundled_dir = Some(dir.join("bundled"));
    plugin(dir, "bundled/tool", REMOVE_ID, READY);
    let user = plugin(dir, "local/tool", REMOVE_ID, READY);
    let add = wire::request_line(1, "add", "", vec![(
        "source",
        flea::jsondoc::Json::Str(user.display().to_string()),
    )]);
    assert_eq!(code(ask(&env, &add).0), "");
    super::super::plugins::write(&env, &store::enable_patch(REMOVE_ID, true)).unwrap();
    super::super::plugins::write(&env, &store::setting_patch(REMOVE_ID, "n", &Value::Int(8))).unwrap();
    env
}

#[test]
fn pluginops_remove_with_a_contended_store_keeps_the_override_and_its_settings() {
    let dir = TestDir::new("remove-locked");
    let env = enabled_override(&dir);
    let prior = env.store.read();
    let live = env.dir.join(REMOVE_ID);
    let mut holder = Command::new("flock")
        .args(["-x", "-w", "5"])
        .arg(env.store.lock_file())
        .args(["sh", "-c", "echo locked; cat >/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(holder.stdout.take().unwrap()).read_line(&mut ready).unwrap();
    assert_eq!(ready.trim(), "locked");

    let started = Instant::now();
    let (outcome, listing) = ask(&env, &wire::request_line(2, "remove", REMOVE_ID, Vec::new()));
    let elapsed = started.elapsed();
    drop(holder.stdin.take());
    assert!(holder.wait().unwrap().success());

    assert!(elapsed >= crate::uistore::LOCK_WAIT);
    let error = outcome.unwrap().error.unwrap();
    assert_eq!(error.code, "setting");
    assert!(error.detail.contains("stayed locked by another process"));
    assert!(live.join("manifest.json").is_file());
    assert_eq!(env.store.read(), prior);
    let active = get(&listing, REMOVE_ID);
    assert!(matches!(active.source, Source::Folder(_)));
    assert!(active.enabled);
    assert_eq!(active.settings, [("n".into(), Value::Int(8))]);
}

#[test]
fn pluginops_remove_clears_consent_even_if_source_cleanup_fails_after_rename() {
    for obstruct_source in [false, true] {
        let dir = TestDir::new("remove-settings");
        let env = enabled_override(&dir);
        let source = env.dir.join(".sources").join(REMOVE_ID);
        if obstruct_source {
            dir.assert_contains(&source);
            fs::remove_file(&source).unwrap();
            fs::create_dir(&source).unwrap();
        }
        let (outcome, listing) = ask(&env, &wire::request_line(2, "remove", REMOVE_ID, Vec::new()));
        assert_eq!(code(outcome), if obstruct_source { "write" } else { "" });
        assert!(!env.dir.join(REMOVE_ID).exists());
        assert!(fs::read_dir(&env.dir).unwrap().all(|entry| {
            matches!(entry.unwrap().file_name().to_str(), Some(".sources" | ".locks"))
        }));
        assert_eq!(source.exists(), obstruct_source);
        let active = get(&listing, REMOVE_ID);
        assert_eq!(active.source, Source::Bundled);
        assert!(!active.enabled);
        assert_eq!(active.settings, [("n".into(), Value::Int(3))]);

        let saved = crate::jsondoc::render(&env.store.read());
        let saved = flea::jsondoc::parse(&saved).unwrap();
        assert!(!store::enabled(&saved, REMOVE_ID, false));
        assert!(store::stored_settings(&saved, REMOVE_ID).is_none());
    }
}

#[test]
fn plugin_discovery_refuses_manifest_symlinks_in_both_stores() {
    let dir = TestDir::new("manifest-symlink");
    let mut env = env(&dir);
    env.bundled_dir = Some(dir.join("bundled"));
    let id = "example.linked-manifest";
    let target = plugin(&dir, "local/tool", id, READY).join("manifest.json");
    for store in ["bundled", "config/flea/plugins"] {
        let folder = dir.dir(&format!("{store}/tool"));
        std::os::unix::fs::symlink(&target, folder.join("manifest.json")).unwrap();
    }

    let (_, listing) = ask(&env, r#"{"c":"plugins","op":"list","id":1}"#);
    assert!(listing.plugins.iter().all(|plugin| plugin.manifest.id != id));
    assert_eq!(get(&listing, "tool").failure.as_ref().unwrap().code, "manifest");
    assert!(listing.plugins.iter().all(|plugin| plugin.source != Source::Bundled));
}
