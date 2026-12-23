// Add and Update from Git, and the plugins request on a real backend's own stdin and stdout.
use super::plugins_tests::{ask, code, env, get, plugin, READY};
use super::{pluginadd, plugins};
use super::testdir::TestDir;
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::schema::Value;
use flea::ui_logic_plugin_settings::wire::{self, Reply, Source};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const CHILD: &str = "FLEA_PLUGINS_PROTOCOL_CHILD";
const CHILD_TEST: &str = "backend::pluginadd_tests::backend_child";
const SWITCH_CHILD: &str = "FLEA_PLUGINS_SWITCH_CHILD";
const SWITCH_TEST: &str = "backend::pluginadd_tests::stale_switch_child";
const SWITCH_PLUGIN: &str = "example.file-icons";

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").stdout(Stdio::null()).stderr(Stdio::null()).status().expect("git runs");
    assert!(status.success(), "git {args:?}");
}

#[test]
fn st2_backend_a_git_add_names_its_origin_and_update_pulls_the_new_version() {
    let dir = TestDir::new("st2-git");
    let env = env(&dir);
    let repo = plugin(&dir, "repo", "me.gitted", READY);
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "--quiet", "-m", "one"]);
    let url = format!("file://{}", repo.display());
    let (done, listing) = ask(&env, &format!(r#"{{"c":"plugins","op":"add","id":1,"source":"{url}"}}"#));
    assert_eq!(code(done), "");
    assert_eq!(get(&listing, "me.gitted").source, Source::Git(url.clone()));
    let manifest = repo.join("manifest.json");
    let bumped = std::fs::read_to_string(&manifest).unwrap().replace("\"1.0.0\"", "\"1.1.0\"");
    dir.replace_file(&manifest, &bumped);
    git(&repo, &["commit", "--quiet", "-am", "two"]);
    let (done, listing) = ask(&env, r#"{"c":"plugins","op":"update","id":2,"plugin":"me.gitted"}"#);
    let done = done.unwrap();
    assert_eq!((done.error, done.version.as_str()), (None, "1.1.0"));
    assert_eq!(get(&listing, "me.gitted").manifest.version, "1.1.0");
    std::fs::remove_dir_all({ dir.assert_contains(&repo); &repo }).unwrap();
    let (failed, _) = ask(&env, r#"{"c":"plugins","op":"update","id":3,"plugin":"me.gitted"}"#);
    assert_eq!(failed.unwrap().error.map(|e| (e.code, e.detail)), Some(("git", url)), "an origin that is gone cannot be fetched");
    let (refused, _) = ask(&env, &format!(r#"{{"c":"plugins","op":"add","id":4,"source":"file://{}"}}"#, dir.join("nowhere").display()));
    assert_eq!(code(refused), "git");
}

#[test]
fn st2_backend_update_refuses_a_plugin_added_from_a_folder() {
    let dir = TestDir::new("st2-noupd");
    let env = env(&dir);
    let source = plugin(&dir, "src", "me.local", READY);
    ask(&env, &format!(r#"{{"c":"plugins","op":"add","id":1,"source":"{}"}}"#, source.display()));
    assert_eq!(code(ask(&env, r#"{"c":"plugins","op":"update","id":2,"plugin":"me.local"}"#).0), "git");
}

// Re-execute the real CLI entry point with --backend in an isolated process.
#[test]
fn backend_child() {
    if std::env::var_os(CHILD).is_some() {
        crate::serve_backend();
    }
}

#[test]
fn st2_backend_protocol_a_real_backend_answers_plugins_lines_off_its_loop() {
    let dir = TestDir::new("st2-proto");
    let source = plugin(&dir, "src", "me.wired", READY);
    let mut child = Command::new("timeout").arg("60").arg(std::env::current_exe().unwrap())
        .args([CHILD_TEST, "--exact", "--nocapture", "--", "--backend"])
        .env(CHILD, "1").env("HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.join("cache")).env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state")).env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_RUNTIME_DIR", dir.path()).env("OMARCHY_PATH", dir.join("omarchy"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().expect("backend child");
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut next = |kind: &str| loop {
        let line = out.next().expect("the backend answers").unwrap();
        if let Some(at) = line.find("{\"t\":") {
            let line = line[at..].to_string();
            if wire::parse(&line).is_ok() && line.contains(&format!("\"t\":\"{kind}\"")) {
                return line;
            }
        }
    };
    writeln!(stdin, r#"{{"c":"plugins","op":"add","id":11,"source":"{}"}}"#, source.display()).unwrap();
    let outcome = next(wire::RESULT);
    assert!(outcome.contains("\"id\":11") && outcome.contains("\"ok\":true"), "{outcome}");
    let Ok(Reply::Listing(listing)) = wire::parse(&next(wire::LISTING)) else { panic!() };
    assert_eq!(listing.id, 11);
    assert!(!get(&listing, "me.wired").enabled);
    writeln!(stdin, r#"{{"c":"plugins","op":"enable","id":12,"plugin":"me.wired"}}"#).unwrap();
    assert!(next(wire::RESULT).contains("\"ok\":true"));
    let Ok(Reply::Listing(listing)) = wire::parse(&next(wire::LISTING)) else { panic!() };
    assert!(get(&listing, "me.wired").enabled && get(&listing, "me.wired").failure.is_none());
    writeln!(stdin, "{{\"c\":\"quit\"}}").unwrap();
    drop(stdin);
    assert!(child.wait().unwrap().success());
    let state = std::fs::read_to_string(dir.join("state/flea/ui.json")).unwrap();
    assert!(state.contains("\"me.wired\""), "the switch reached the real ui.json: {state}");
}

#[test]
fn stale_switch_child() {
    if std::env::var_os(SWITCH_CHILD).is_none() {
        return;
    }
    let env = plugins::Env::user().unwrap();
    let (_, listing) = ask(&env, &wire::request_line(1, "list", "", Vec::new()));
    let displayed = get(&listing, SWITCH_PLUGIN);
    assert_eq!(displayed.source, Source::Bundled);
    assert!(!displayed.enabled);
    let expected = ("expectedIdentity", Json::Str(displayed.identity.clone()));
    let enable = wire::request_line(2, "enable", SWITCH_PLUGIN, vec![expected.clone()]);
    let set = wire::request_line(3, "set", SWITCH_PLUGIN, vec![
        expected,
        ("key", Json::Str("n".into())),
        ("value", Json::Num("8".into())),
    ]);
    println!("resolved bundled plugin");
    std::io::stdout().flush().unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "published");
    for request in [enable, set] {
        let (outcome, listing) = ask(&env, &request);
        assert_eq!(code(outcome), "busy");
        let refreshed = get(&listing, SWITCH_PLUGIN);
        assert_ne!(refreshed.identity, displayed.identity);
        assert!(!refreshed.enabled);
        assert_eq!(refreshed.settings, [("n".into(), Value::Int(3))]);
    }
}

#[test]
fn queued_bundled_mutations_cannot_change_an_override_added_by_another_process() {
    let dir = TestDir::new("add-stale-switch");
    let mut env = env(&dir);
    let bundled = dir.join("bundled");
    env.bundled_dir = Some(bundled.clone());
    plugin(&dir, "bundled/tool", SWITCH_PLUGIN, READY);
    let script = format!("#!/bin/sh\ntouch \"$0.started\"\n{}", READY.trim_start_matches("#!/bin/sh\n"));
    let user = plugin(&dir, "local/tool", SWITCH_PLUGIN, &script);
    let mut child = Command::new("timeout")
        .arg("30")
        .arg(std::env::current_exe().unwrap())
        .args([SWITCH_TEST, "--exact", "--nocapture"])
        .env(SWITCH_CHILD, "1")
        .env("HOME", dir.path())
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("FLEA_BUNDLED_PLUGINS_DIR", bundled)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut input = child.stdin.take().unwrap();
    assert!(
        (&mut out)
            .lines()
            .any(|line| line.unwrap().ends_with("resolved bundled plugin"))
    );
    pluginadd::add(&env, user.to_str().unwrap()).unwrap();
    writeln!(input, "published").unwrap();
    drop(input);
    assert!(child.wait().unwrap().success());

    let found = plugins::find(&env, SWITCH_PLUGIN).unwrap();
    assert_eq!(found.folder, Some(env.dir.join(SWITCH_PLUGIN)));
    assert_eq!(found.plugin.source, Source::Folder(user.display().to_string()));
    assert!(!found.plugin.enabled);
    assert!(!env.dir.join(SWITCH_PLUGIN).join("bin/run.started").exists());
}


fn git_plugin(dir: &TestDir, folder: &str, id: &str) -> std::path::PathBuf {
    let repo = plugin(dir, folder, id, READY);
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "--quiet", "-m", "initial"]);
    repo
}

fn git_add(env: &plugins::Env, repo: &Path) {
    let url = format!("file://{}", repo.display());
    let add = wire::request_line(1, "add", "", vec![("source", Json::Str(url))]);
    assert_eq!(code(ask(env, &add).0), "");
}

#[test]
fn pluginadd_refuses_a_git_update_that_renames_an_enabled_override() {
    let dir = TestDir::new("plugin-update-rename");
    let mut env = env(&dir);
    let id = "example.box";
    env.bundled_dir = Some(dir.join("bundled"));
    plugin(&dir, "bundled/tool", id, &format!(
        "#!/bin/sh\nread hello\ntouch '{}'\necho '{{\"op\":\"ready\"}}'\n",
        dir.join("bundle-started").display()
    ));
    let repo = git_plugin(&dir, "upstream", id);
    git_add(&env, &repo);
    assert_eq!(code(ask(&env, &wire::request_line(2, "enable", id, Vec::new())).0), "");
    plugins::write(&env, &flea::ui_logic_plugin_settings::store::setting_patch(id, "n", &Value::Int(8))).unwrap();
    let before = plugins::find(&env, id).unwrap().plugin;
    let state = env.store.read();
    let checkout = env.dir.join(id);
    let head = std::fs::read(checkout.join(".git/logs/HEAD")).unwrap();
    let manifest = std::fs::read_to_string(checkout.join("manifest.json")).unwrap();
    dir.replace_file(&repo.join("manifest.json"), &manifest.replace(id, "example.box-next"));
    git(&repo, &["commit", "--quiet", "-am", "rename plugin"]);

    let update = crate::plugincli::request(&env, "update", id).unwrap();
    let (outcome, listing) = ask(&env, &update);
    let current = get(&listing, id);
    assert_eq!(code(outcome), "git");
    assert_eq!(current.identity, before.identity);
    assert_eq!(current.source, before.source);
    assert_eq!(current.settings, before.settings);
    assert!(current.enabled && current.failure.is_none());
    assert_eq!(env.store.read(), state);
    assert_eq!(std::fs::read(checkout.join(".git/logs/HEAD")).unwrap(), head);
    assert_eq!(std::fs::read_to_string(checkout.join("manifest.json")).unwrap(), manifest);
    assert!(!dir.join("bundle-started").exists());
    super::pluginruntime::stop(&env, id);
}

#[test]
fn pluginadd_rejects_a_queued_cli_update_after_the_git_copy_is_replaced() {
    let dir = TestDir::new("plugin-update-replacement");
    let env = env(&dir);
    let id = "example.box";
    git_add(&env, &git_plugin(&dir, "upstream-a", id));
    let stale = crate::plugincli::request(&env, "update", id).unwrap();
    assert_eq!(code(ask(&env, &wire::request_line(2, "remove", id, Vec::new())).0), "");
    let repo = git_plugin(&dir, "upstream-b", id);
    git_add(&env, &repo);
    let current = plugins::find(&env, id).unwrap().plugin;
    dir.file("upstream-b/new.txt", "from B\n");
    git(&repo, &["add", "new.txt"]);
    git(&repo, &["commit", "--quiet", "-m", "new file"]);

    let (outcome, listing) = ask(&env, &stale);
    assert_eq!(code(outcome), "busy");
    assert_eq!(get(&listing, id).identity, current.identity);
    assert!(!env.dir.join(id).join("new.txt").exists());
}

#[test]
fn pluginadd_current_and_fast_forward_updates_preserve_local_files() {
    let dir = TestDir::new("plugin-update-local-files");
    let env = env(&dir);
    let id = "example.local-files";
    let repo = git_plugin(&dir, "upstream", id);
    dir.file("upstream/README.md", "original\n");
    dir.file("upstream/.gitignore", "cache.txt\n");
    git(&repo, &["add", "README.md", ".gitignore"]);
    git(&repo, &["commit", "--quiet", "-m", "add readme"]);
    git_add(&env, &repo);
    let checkout = env.dir.join(id);
    let update = crate::plugincli::request(&env, "update", id).unwrap();
    let before = plugins::find(&env, id).unwrap().plugin.identity;
    dir.file("config/flea/plugins/example.local-files/state.txt", "local state\n");
    dir.file("config/flea/plugins/example.local-files/cache.txt", "local cache\n");
    dir.replace_file(&checkout.join("README.md"), "local readme\n");

    let assert_kept = || {
        assert_eq!(plugins::find(&env, id).unwrap().plugin.identity, before);
        assert_eq!(std::fs::read_to_string(checkout.join("state.txt")).unwrap(), "local state\n");
        assert_eq!(std::fs::read_to_string(checkout.join("README.md")).unwrap(), "local readme\n");
    };
    assert_eq!(code(ask(&env, &update).0), "");
    assert_kept();

    dir.file("upstream/asset.txt", "new upstream asset\n");
    git(&repo, &["add", "asset.txt"]);
    git(&repo, &["commit", "--quiet", "-m", "add asset"]);
    assert_eq!(code(ask(&env, &update).0), "");
    assert!(checkout.join("asset.txt").is_file());
    assert_kept();

    dir.replace_file(&repo.join("README.md"), "upstream readme\n");
    git(&repo, &["commit", "--quiet", "-am", "edit readme"]);
    assert_eq!(code(ask(&env, &update).0), "git");
    assert_kept();

    dir.replace_file(&checkout.join("README.md"), "original\n");
    dir.file("upstream/cache.txt", "upstream cache\n");
    git(&repo, &["add", "-f", "cache.txt"]);
    git(&repo, &["commit", "--quiet", "-m", "track cache"]);
    assert_eq!(code(ask(&env, &update).0), "git");
    assert_eq!(std::fs::read_to_string(checkout.join("cache.txt")).unwrap(), "local cache\n");
    assert_eq!(std::fs::read_to_string(checkout.join("README.md")).unwrap(), "original\n");
}

#[test]
fn pluginadd_refuses_a_fast_forward_with_a_non_executable_entry() {
    let dir = TestDir::new("plugin-update-bad-entry");
    let env = env(&dir);
    let id = "example.bad-entry";
    let repo = git_plugin(&dir, "upstream", id);
    git_add(&env, &repo);
    let head_path = env.dir.join(id).join(".git/logs/HEAD");
    let head = std::fs::read(&head_path).unwrap();
    git(&repo, &["update-index", "--chmod=-x", "bin/run"]);
    git(&repo, &["commit", "--quiet", "-m", "drop executable bit"]);

    let update = crate::plugincli::request(&env, "update", id).unwrap();
    assert_eq!(code(ask(&env, &update).0), "git");
    assert_eq!(std::fs::read(head_path).unwrap(), head);
    assert!(super::pluginfs::entry(&env.dir.join(id), "bin/run").is_ok());
}

#[path = "pluginadd_revision_tests.rs"]
pub(super) mod revisions;
