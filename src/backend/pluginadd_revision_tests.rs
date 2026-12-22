use super::{ask, code, env, get, git, git_add, plugin, plugins, wire, TestDir, CHILD, CHILD_TEST};
use crate::backend::{pluginadd, pluginruntime};
use flea::jsondoc::{self, Json};
use flea::ui_logic_plugin_settings::store;
use std::cell::RefCell;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const ID: &str = "example.revision";

type TestHook = RefCell<Option<Box<dyn FnOnce()>>>;

thread_local! {
    pub(in crate::backend) static AFTER_SETTINGS_FIND: TestHook = const { RefCell::new(None) };
    pub(in crate::backend) static BEFORE_START_RESULT: TestHook = const { RefCell::new(None) };
}

pub(in crate::backend) fn run_hook(hook: &'static std::thread::LocalKey<TestHook>) {
    if let Some(run) = hook.take() {
        run();
    }
}

fn request(op: &str, id: &str) -> String {
    wire::request_line(1, op, id, Vec::new())
}

fn action(id: &str) -> String {
    format!(r#"{{"c":"plugins","op":"runtime","id":2,"plugin":"{id}","request":{{"op":"run","action":"go","paths":[]}}}}"#)
}

fn reply(env: &plugins::Env, id: &str) -> Json {
    jsondoc::parse(&plugins::handle(&action(id), env)[0]).unwrap()
}

fn assert_action(reply: &Json, text: &str) {
    assert_eq!(reply.get("ok").and_then(Json::as_bool), Some(true), "{reply:?}");
    let answer = reply.get("message").unwrap();
    assert_eq!(answer.get("text").and_then(Json::as_str), Some(text));
}

fn script(dir: &TestDir, version: &str, ready_gate: &str) -> String {
    format!(
        r#"#!/bin/sh
read hello
printf '%s\n' "$$" >> '{root}/{version}.hellos'
{ready_gate}
echo '{{"op":"ready"}}'
while read line; do
    case "$line" in
        *'"op":"cancel"'*) continue ;;
    esac
    if [ -f '{root}/hold' ]; then
        echo received > '{root}/received'
        while [ ! -f '{root}/release' ]; do sleep 0.01; done
    fi
    echo run >> '{root}/{version}.runs'
    echo '{{"op":"done","text":"{version}"}}'
done
"#,
        root = dir.path().display(),
    )
}

fn install(dir: &TestDir, env: &plugins::Env, gate: &str) {
    let repo = plugin(dir, "repo", ID, &script(dir, "v1", gate));
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "--quiet", "-m", "initial"]);
    git_add(env, &repo);
}

fn advance(dir: &TestDir) {
    let manifest = dir.join("repo/manifest.json");
    let changed = fs::read_to_string(&manifest).unwrap()
        .replace("bin/run", "bin/new")
        .replace("1.0.0", "2.0.0");
    dir.replace_file(&manifest, &changed);
    git(&dir.join("repo"), &["rm", "bin/run"]);
    dir.dir("repo/bin");
    dir.script("repo/bin/new", &script(dir, "v2", ""));
    git(&dir.join("repo"), &["add", "-A"]);
    git(&dir.join("repo"), &["commit", "--quiet", "-m", "new entry"]);
}

fn last_pid(dir: &TestDir, version: &str) -> String {
    fs::read_to_string(dir.join(&format!("{version}.hellos")))
        .unwrap().lines().last().unwrap().to_owned()
}

fn wait_for_idle(pid: &str) {
    let path = format!("/proc/{pid}");
    let deadline = Instant::now() + Duration::from_secs(36);
    while Path::new(&path).exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!Path::new(&path).exists(), "worker must exit at its idle deadline");
}

fn backend_child(dir: &TestDir) -> std::process::Child {
    Command::new("timeout").arg("60").arg(std::env::current_exe().unwrap())
        .args([CHILD_TEST, "--exact", "--nocapture", "--", "--backend"])
        .env(CHILD, "1").env("HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.join("cache")).env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state")).env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_RUNTIME_DIR", dir.path()).env("OMARCHY_PATH", dir.join("omarchy"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().unwrap()
}

#[path = "pluginadd_startup_tests.rs"]
mod startup;

#[test]
fn one_backend_retires_its_worker_after_a_second_backend_fast_forwards() {
    let dir = TestDir::new("plugin-update-two-hosts");
    let env = env(&dir);
    install(&dir, &env, "");
    plugins::write(&env, &store::enable_patch(ID, true)).unwrap();
    let identity = plugins::find(&env, ID).unwrap().plugin.identity;
    git(&env.dir.join(ID), &["pack-refs", "--all"]);

    let mut child = backend_child(&dir);
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask_host = |line: &str, tag: &str| {
        writeln!(stdin, "{line}").unwrap();
        stdout.by_ref().find_map(|line| {
            let line = line.unwrap();
            let line = &line[line.find(r#"{"t":"#)?..];
            let doc = jsondoc::parse(line).ok()?;
            (doc.get("t").and_then(Json::as_str) == Some(tag)).then(|| (line.to_owned(), doc))
        }).expect("backend answers")
    };

    assert_action(&ask_host(&action(ID), "pluginruntime").1, "v1");
    let old_pid = format!("/proc/{}", last_pid(&dir, "v1"));
    advance(&dir);
    assert_eq!(code(ask(&env, &request("update", ID)).0), "");
    assert!(Path::new(&old_pid).exists(), "the other host owns the old worker");
    assert!(!env.dir.join(ID).join("bin/run").exists());

    let (listing, _) = ask_host(&request("list", ""), wire::LISTING);
    let wire::Reply::Listing(listing) = wire::parse(&listing).unwrap() else { panic!() };
    assert_eq!(get(&listing, ID).identity, identity);
    assert_eq!(get(&listing, ID).manifest.version, "2.0.0");
    assert!(!Path::new(&old_pid).exists());
    assert_action(&ask_host(&action(ID), "pluginruntime").1, "v2");
    wait_for_idle(&last_pid(&dir, "v2"));
    assert_action(&ask_host(&action(ID), "pluginruntime").1, "v2");
    assert_eq!(fs::read_to_string(dir.join("v1.runs")).unwrap().lines().count(), 1);

    writeln!(stdin, "{{\"c\":\"quit\"}}").unwrap();
    drop(stdin);
    assert!(child.wait().unwrap().success());
    pluginruntime::stop(&env, ID);
}

#[test]
fn fast_forward_stops_the_session_recreated_between_fetch_and_merge() {
    let dir = TestDir::new("plugin-update-between");
    let env = env(&dir);
    install(&dir, &env, "");
    assert_eq!(code(ask(&env, &request("enable", ID)).0), "");
    let first = last_pid(&dir, "v1");
    advance(&dir);

    let mut recreated = String::new();
    let update = jsondoc::parse(&request("update", ID)).unwrap();
    pluginadd::update_with(&env, ID, &update, || {
        assert_action(&reply(&env, ID), "v1");
        recreated = last_pid(&dir, "v1");
        assert_ne!(recreated, first);
    }).unwrap();

    assert!(!Path::new(&format!("/proc/{recreated}")).exists());
    assert_action(&reply(&env, ID), "v2");
    assert_eq!(fs::read_to_string(dir.join("v1.runs")).unwrap().lines().count(), 1);
    pluginruntime::stop(&env, ID);
}

#[test]
fn delayed_revision_snapshots_leave_the_current_transfer_running() {
    let attempts = ["listing", "request"].map(|path| {
        let dir = TestDir::new("plugin-stale-revision");
        let env = env(&dir);
        install(&dir, &env, "");
        assert_eq!(code(ask(&env, &request("enable", ID)).0), "");
        let generation = pluginruntime::listing_generation();
        let listing = plugins::installed(&env);
        let old = listing.iter().find(|copy| copy.plugin.manifest.id == ID).unwrap();
        advance(&dir);
        assert_eq!(code(ask(&env, &request("update", ID)).0), "");
        let pid = format!("/proc/{}", last_pid(&dir, "v2"));
        dir.file("hold", "");

        let result = std::thread::scope(|scope| {
            let transfer = scope.spawn(|| reply(&env, ID));
            let deadline = Instant::now() + Duration::from_secs(5);
            while !dir.join("received").exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let received = dir.join("received").exists();
            let stale_code = if received {
                if path == "listing" {
                    pluginruntime::reconcile(&env, generation, &listing);
                    None
                } else {
                    pluginruntime::shutdown_tests::call_snapshot(&env, old).err().map(|error| error.code)
                }
            } else {
                None
            };
            let alive = Path::new(&pid).exists();
            dir.file("release", "");
            (path, received, alive, stale_code, transfer.join().unwrap())
        });
        pluginruntime::stop(&env, ID);
        result
    });
    assert!(attempts.iter().all(|(_, received, alive, _, _)| *received && *alive), "{attempts:?}");
    for (path, _, _, stale_code, answer) in attempts {
        if path == "request" {
            assert_eq!(stale_code, Some("busy"));
        }
        assert_eq!(answer.get("message").unwrap().get("op").and_then(Json::as_str), Some("done"));
        assert_action(&answer, "v2");
    }
}

#[test]
fn delayed_plugin_settings_cannot_stop_a_newly_enabled_transfer() {
    let dir = TestDir::new("plugin-stale-settings");
    let env = env(&dir);
    install(&dir, &env, "");
    assert!(!plugins::find(&env, ID).unwrap().plugin.enabled);
    let (paused, at_snapshot) = std::sync::mpsc::channel();
    let (resume, after_enable) = std::sync::mpsc::channel();
    let (received, alive, answer) = std::thread::scope(|scope| {
        let settings_env = &env;
        let settings = scope.spawn(move || {
            AFTER_SETTINGS_FIND.set(Some(Box::new(move || {
                paused.send(()).unwrap();
                after_enable.recv_timeout(Duration::from_secs(10)).unwrap();
            })));
            let set = format!(r#"{{"c":"plugins","op":"set","id":1,"plugin":"{ID}","key":"n","value":7}}"#);
            assert_eq!(code(ask(settings_env, &set).0), "");
        });
        at_snapshot.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(code(ask(&env, &request("enable", ID)).0), "");
        let pid = format!("/proc/{}", last_pid(&dir, "v1"));
        dir.file("hold", "");
        let transfer = scope.spawn(|| reply(&env, ID));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dir.join("received").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let received = dir.join("received").exists();
        resume.send(()).unwrap();
        let settings = settings.join();
        let alive = Path::new(&pid).exists();
        dir.file("release", "");
        settings.unwrap();
        (received, alive, transfer.join().unwrap())
    });
    pluginruntime::stop(&env, ID);
    assert!(received, "the transfer must be in flight before the set resumes");
    assert!(alive, "the delayed set stopped the newly enabled worker: {answer:?}");
    assert_eq!(answer.get("message").unwrap().get("op").and_then(Json::as_str), Some("done"));
    assert_action(&answer, "v1");
}

#[test]
fn delayed_plugin_start_failure_cannot_poison_same_head_recovery() {
    let dir = TestDir::new("plugin-stale-start");
    let env = env(&dir);
    install(&dir, &env, &format!("[ -f '{}' ] || exit 1", dir.join("ready").display()));
    let initial = plugins::find(&env, ID).unwrap();
    let (paused, failed) = std::sync::mpsc::channel();
    let (resume, recovered) = std::sync::mpsc::channel();
    let pid = std::thread::scope(|scope| {
        let enable_env = &env;
        let enable = scope.spawn(move || {
            BEFORE_START_RESULT.set(Some(Box::new(move || {
                paused.send(()).unwrap();
                recovered.recv_timeout(Duration::from_secs(10)).unwrap();
            })));
            assert_eq!(code(ask(enable_env, &request("enable", ID)).0), "");
        });
        failed.recv_timeout(Duration::from_secs(5)).unwrap();
        let first = last_pid(&dir, "v1");
        dir.file("ready", "");
        let (outcome, listing) = ask(&env, &request("update", ID));
        assert_eq!(code(outcome), "");
        assert!(get(&listing, ID).failure.is_none());
        assert_eq!(plugins::find(&env, ID).unwrap().revision, initial.revision);
        let second = last_pid(&dir, "v1");
        assert_ne!(second, first);
        assert_eq!(fs::read_to_string(dir.join("v1.hellos")).unwrap().lines().count(), 2);
        let pid = format!("/proc/{second}");
        assert!(Path::new(&pid).exists(), "recovery must finish its second hello");
        resume.send(()).unwrap();
        enable.join().unwrap();
        pid
    });
    let (_, listing) = ask(&env, &request("list", ""));
    let alive = Path::new(&pid).exists();
    let answer = reply(&env, ID);
    pluginruntime::stop(&env, ID);
    assert!(get(&listing, ID).failure.is_none(), "the late hello failure poisoned the recovered worker");
    assert!(alive, "the recovered worker was retired");
    assert_action(&answer, "v1");
    assert_eq!(fs::read_to_string(dir.join("v1.hellos")).unwrap().lines().count(), 2);
}

#[test]
fn current_git_update_retries_a_failed_hello() {
    let dir = TestDir::new("plugin-current-recovery");
    let env = env(&dir);
    install(&dir, &env, &format!("[ -f '{}' ] || exit 1", dir.join("ready").display()));
    let (_, listing) = ask(&env, &request("enable", ID));
    assert_eq!(get(&listing, ID).failure.as_ref().unwrap().code, "start");
    let generation = pluginruntime::listing_generation();
    let failed = plugins::installed(&env);
    let first = last_pid(&dir, "v1");
    dir.file("ready", "");
    let (outcome, listing) = ask(&env, &request("update", ID));
    assert_eq!(code(outcome), "");
    assert!(get(&listing, ID).failure.is_none());
    assert_ne!(last_pid(&dir, "v1"), first);
    pluginruntime::reconcile(&env, generation, &failed);
    assert!(plugins::find(&env, ID).unwrap().plugin.failure.is_none());
    assert_action(&reply(&env, ID), "v1");
    assert_eq!(fs::read_to_string(dir.join("v1.hellos")).unwrap().lines().count(), 2);
    pluginruntime::stop(&env, ID);
}

#[test]
fn checkout_contention_leaves_preferences_and_other_plugins_available() {
    let dir = TestDir::new("plugin-lock-separation");
    let env = env(&dir);
    let other = "example.other-checkout";
    install(&dir, &env, "");
    plugin(&dir, &format!("config/flea/plugins/{other}"), other, &script(&dir, "other", ""));
    plugins::write(&env, &store::enable_patch(ID, true)).unwrap();
    plugins::write(&env, &store::enable_patch(other, true)).unwrap();
    let mut aliased = env.clone();
    aliased.dir = dir.join("shared-plugins");
    std::os::unix::fs::symlink(&env.dir, &aliased.dir).unwrap();
    let merging = plugins::checkout::lock(&aliased, ID).unwrap();
    let started = Instant::now();
    let patch = crate::jsondoc::parse(r#"{"hidden":true}"#).unwrap();
    let saved = env.store.update(&patch).unwrap();
    assert_eq!(saved.get("hidden").and_then(crate::jsondoc::Json::as_bool), Some(true));
    assert_action(&reply(&env, other), "other");
    assert!(started.elapsed() < crate::uistore::LOCK_WAIT);

    assert_eq!(reply(&env, ID).get("code").and_then(Json::as_str), Some("busy"));
    assert!(started.elapsed() > crate::uistore::LOCK_WAIT);
    assert_action(&reply(&env, other), "other");
    assert!(plugins::find(&env, other).unwrap().plugin.failure.is_none());
    assert!(plugins::find(&env, ID).unwrap().plugin.failure.is_none());
    drop(merging);
    assert_action(&reply(&env, ID), "v1");
    pluginruntime::stop(&env, ID);
    pluginruntime::stop(&env, other);
}

#[test]
fn ui_lock_timeout_leaves_a_plugin_start_retryable() {
    let dir = TestDir::new("plugin-ui-lock-retry");
    let env = env(&dir);
    install(&dir, &env, "");
    plugins::write(&env, &store::enable_patch(ID, true)).unwrap();
    let held = env.store.locked().unwrap();
    let ready = action(ID).replace(r#""op":"run","action":"go","paths":[]"#, r#""op":"ready""#);
    let result = jsondoc::parse(&plugins::handle(&ready, &env)[0]).unwrap();
    assert_eq!(result.get("code").and_then(Json::as_str), Some("busy"));
    let found = plugins::find(&env, ID).unwrap();
    plugins::check_start(&env, &found, pluginruntime::epoch(&env, ID));
    assert!(plugins::find(&env, ID).unwrap().plugin.failure.is_none());
    drop(held);
    assert_action(&reply(&env, ID), "v1");
    pluginruntime::stop(&env, ID);
}
