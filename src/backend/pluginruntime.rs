//! One supervised session per installed checkout revision in this host process.
use super::plugins::{self, checkout, Env, Installed};
use flea::jsondoc::Json;
use flea::plugin_runtime::{protocol, Config, Reply, Runtime};
use flea::ui_logic_plugin_settings::builtin::TAILSCALE;
use flea::ui_logic_plugin_settings::manifest::{Invalid, Manifest};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Registry {
    generation: u64,
    epochs: HashMap<PathBuf, u64>,
    closed: bool,
    live: HashMap<PathBuf, Runtime>,
}

impl Registry {
    fn epoch(&self, key: &Path) -> u64 {
        self.epochs.get(key).copied().unwrap_or_default()
    }

    // The listing watermark is shared, but only a transition for this key supersedes its work.
    fn advance(&mut self, key: &Path) -> u64 {
        self.generation += 1;
        self.epochs.insert(key.to_owned(), self.generation);
        self.generation
    }

    fn stop(&mut self, key: &Path) -> Option<Runtime> {
        self.advance(key);
        self.live.remove(key)
    }

    fn record_start(&mut self, env: &Env, found: &Installed, result: Result<(), Invalid>) {
        let id = &found.plugin.manifest.id;
        let changed = match result {
            Ok(()) => plugins::failures::clear_start(env, id),
            Err(error) if error.code == "busy" => return,
            Err(error) => plugins::failures::record_start(env, found, error),
        };
        if changed {
            self.advance(&key(env, id));
        }
    }
}

static RUNNING: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);
const MAX_PLUGINS: usize = 64;

fn saved_settings(env: &Env, found: &Installed) -> Result<Json, String> {
    let _checkout = checkout::runtime_lock(env, &found.plugin.manifest.id)?;
    checkout::settings(env, found)
}

fn matches(runtime: &Runtime, found: &Installed) -> bool {
    found.folder.as_deref() == Some(runtime.folder())
        && found.plugin.identity == runtime.identity()
        && found.revision == runtime.revision()
}

fn key(env: &Env, id: &str) -> PathBuf {
    env.dir.join(id)
}

pub(super) fn start(env: &Env, found: &Installed, epoch: &mut u64) -> Result<(), Invalid> {
    if found.plugin.manifest.block("previewer").is_some() {
        return super::pluginpreview::check(env, found);
    }
    let runtime = session(env, found, epoch)?;
    runtime
        .call_with_settings(
            None,
            || saved_settings(env, found),
            &mut |_| {},
        )
        .map(|_| ())
        .map_err(|e| start_failure(&found.plugin.manifest, e))
}

// plugins.invalid.start names the plugin for a hello timeout; every other runtime failure keeps its error as %1.
pub(super) fn start_failure(manifest: &Manifest, error: String) -> Invalid {
    if checkout::retryable(&error) {
        Invalid::new("busy", &manifest.id)
    } else if error == protocol::HELLO_TIMEOUT {
        Invalid::new("start", manifest.name.clone())
    } else {
        Invalid::new("start", error)
    }
}

fn session(env: &Env, found: &Installed, epoch: &mut u64) -> Result<Runtime, Invalid> {
    session_at(&RUNNING, env, found, epoch)
}

fn session_at(
    registry: &Mutex<Registry>,
    env: &Env,
    found: &Installed,
    epoch: &mut u64,
) -> Result<Runtime, Invalid> {
    let manifest = &found.plugin.manifest;
    if manifest.kinds.iter().all(|kind| kind == "previewer") {
        return Err(Invalid::new(
            "start",
            "a previewer runs only in the thumbnail sandbox",
        ));
    }
    let folder = found
        .folder
        .clone()
        .ok_or_else(|| Invalid::new("builtin", &manifest.id))?;
    let key = key(env, &manifest.id);
    let checkout = checkout::runtime_lock(env, &manifest.id)
        .and_then(|guard| checkout::check_copy(env, found).map(|()| guard))
        .map_err(|error| start_failure(manifest, error))?;
    let (retired, result) = {
        let mut held = registry.lock().unwrap_or_else(|p| p.into_inner());
        if held.closed {
            return Err(Invalid::new("start", "plugin host stopped"));
        }
        if held.epoch(&key) != *epoch {
            return Err(Invalid::new("busy", &manifest.id));
        }
        let retired: Vec<_> = held.live
            .extract_if(|registered, runtime| {
                runtime.is_stopped() || (*registered == key && !matches(runtime, found))
            })
            .collect();
        for (key, _) in &retired {
            held.advance(key);
        }
        let result = if let Some(runtime) = held.live.get(&key) {
            Ok(runtime.clone())
        } else if held.live.len() >= MAX_PLUGINS {
            Err(Invalid::new("start", "too many running plugins"))
        } else {
            let startup_env = env.clone();
            let startup_copy = found.clone();
            let runtime = Runtime::new(Config {
                folder,
                identity: found.plugin.identity.clone(),
                revision: found.revision.clone(),
                // The worker takes the checkout lock without holding RUNNING.
                startup_lock: Some(std::sync::Arc::new(move || {
                    let checkout =
                        checkout::runtime_lock(&startup_env, &startup_copy.plugin.manifest.id)?;
                    checkout::settings(&startup_env, &startup_copy)?;
                    Ok(checkout)
                })),
                on_event: replies::event_sink_for(manifest),
                manifest: manifest.clone(),
                hello: plugins::greeting(manifest, None),
                ready_timeout: env.ready_deadline,
                request_timeout: Duration::from_secs(30),
                idle_timeout: Duration::from_secs(30),
            });
            held.advance(&key);
            held.live.insert(key.clone(), runtime.clone());
            Ok(runtime)
        };
        *epoch = held.epoch(&key);
        (retired, result)
    };
    drop(checkout);
    for (_, runtime) in retired {
        runtime.shutdown();
    }
    result
}

pub(super) fn failure(
    env: &Env, manifest: &Manifest, folder: &std::path::Path, identity: &str, revision: &str,
) -> Option<Invalid> {
    RUNNING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .live
        .get(&key(env, &manifest.id))
        .filter(|runtime| {
            runtime.folder() == folder && runtime.identity() == identity && runtime.revision() == revision
        })?
        .failure()
        .filter(|error| !checkout::retryable(error))
        .map(|e| start_failure(manifest, e))
}

pub(super) fn epoch(env: &Env, id: &str) -> u64 {
    epoch_at(&RUNNING, env, id)
}

fn epoch_at(registry: &Mutex<Registry>, env: &Env, id: &str) -> u64 {
    registry.lock().unwrap_or_else(|p| p.into_inner()).epoch(&key(env, id))
}

fn if_current<T>(key: &Path, epoch: u64, effect: impl FnOnce(&mut Registry) -> T) -> Option<T> {
    let mut held = RUNNING.lock().unwrap_or_else(|p| p.into_inner());
    (!held.closed && held.epoch(key) == epoch).then(|| effect(&mut held))
}

pub(super) fn stop(env: &Env, id: &str) -> u64 {
    let key = key(env, id);
    let (removed, epoch) = {
        let mut held = RUNNING.lock().unwrap_or_else(|p| p.into_inner());
        let removed = held.stop(&key);
        (removed, held.epoch(&key))
    };
    if let Some(runtime) = removed {
        runtime.shutdown();
    }
    epoch
}

fn stop_if_epoch(key: &Path, epoch: u64) {
    let removed = if_current(key, epoch, |held| {
        let runtime = held.live.remove(key)?;
        held.advance(key);
        Some(runtime)
    })
    .flatten();
    if let Some(runtime) = removed {
        runtime.shutdown();
    }
}

pub(super) fn clear_start(env: &Env, id: &str) -> u64 {
    let mut held = RUNNING.lock().unwrap_or_else(|p| p.into_inner());
    let key = key(env, id);
    if plugins::failures::clear_start(env, id) {
        held.advance(&key)
    } else {
        held.epoch(&key)
    }
}

pub(super) fn record_start(env: &Env, found: &Installed, epoch: u64, result: Result<(), Invalid>) {
    if_current(&key(env, &found.plugin.manifest.id), epoch, |held| {
        held.record_start(env, found, result);
    });
}

pub(crate) fn shutdown() {
    shutdown_at(&RUNNING);
}

fn shutdown_at(registry: &Mutex<Registry>) {
    let running = {
        let mut held = registry.lock().unwrap_or_else(|p| p.into_inner());
        held.closed = true;
        std::mem::take(&mut held.live)
    };
    for runtime in running.values() {
        runtime.shutdown();
    }
    drop(running);
}

pub(super) fn listing_generation() -> u64 {
    generation(&RUNNING)
}

fn generation(registry: &Mutex<Registry>) -> u64 {
    registry.lock().unwrap_or_else(|p| p.into_inner()).generation
}

#[path = "pluginruntime_reconcile.rs"]
mod listing;
pub(super) use listing::reconcile;
#[cfg(test)]
use listing::reconcile_at;

fn request_with_progress(
    env: &Env,
    id: &str,
    message: &Json,
    progress: &mut dyn FnMut(Json),
) -> Result<Reply, Invalid> {
    let mut observed = epoch(env, id);
    let found = plugins::find(env, id)?;
    if message.get("op").and_then(Json::as_str) == Some("cancel") {
        stop_if_epoch(&key(env, id), observed);
        return Ok(Reply {
            message: Json::Obj(vec![("op".into(), Json::Str("done".into()))]),
            progress: Vec::new(),
        });
    }
    if !found.plugin.enabled || found.plugin.failure.is_some() {
        return Err(Invalid::new("start", id));
    }
    if found.folder.is_none() {
        let section = message.get("op").and_then(Json::as_str) == Some("section");
        if section && id == TAILSCALE {
            protocol::operation(&found.plugin.manifest, message).map_err(|e| Invalid::new("request", e))?;
            return Ok(tailscale_section::answer(
                &found.plugin,
                tailscale_section::opening(message),
            ));
        }
        return super::pluginshelf::builtin(env, &found, message);
    }
    if message.get("op").and_then(Json::as_str) == Some("ready") {
        start(env, &found, &mut observed)?;
        return Ok(Reply {
            message: Json::Obj(vec![("op".into(), Json::Str("ready".into()))]),
            progress: Vec::new(),
        });
    }
    protocol::operation(&found.plugin.manifest, message).map_err(|e| Invalid::new("request", e))?;
    let result = if message.get("op").and_then(Json::as_str) == Some("preview") {
        super::pluginpreview::preview(env, &found, message)
    } else if let Some(outbound) = replies::filter_emblem_request(message) {
        // The worker uses this snapshot for both its greeting and the run envelope.
        session(env, &found, &mut observed)?
            .call_with_settings(Some(outbound), || saved_settings(env, &found), progress)
            .map_err(|e| start_failure(&found.plugin.manifest, e))
    } else {
        Ok(Reply {
            message: Json::Obj(vec![
                ("op".into(), Json::Str("emblems".into())),
                ("emblems".into(), Json::Obj(Vec::new())),
            ]),
            progress: Vec::new(),
        })
    };
    if let Err(error) = &result {
        let key = key(env, id);
        let removed = if_current(&key, observed, |held| {
            if !matches!(error.code, "busy" | "request") && error.detail != "plugin stopped" {
                held.record_start(env, &found, Err(error.clone()));
            }
            if held.live.get(&key).is_some_and(Runtime::is_stopped) {
                held.stop(&key)
            } else {
                None
            }
        }).flatten();
        if let Some(runtime) = removed {
            runtime.shutdown();
        }
    }
    result
}

pub(super) fn settings(env: &Env, id: &str) {
    let mut observed = epoch(env, id);
    let Ok(found) = plugins::find(env, id) else {
        return;
    };
    #[cfg(test)]
    {
        use super::pluginadd_tests::revisions::{run_hook, AFTER_SETTINGS_FIND};
        run_hook(&AFTER_SETTINGS_FIND);
    }
    if !found.plugin.enabled || found.plugin.failure.is_some() {
        stop_if_epoch(&key(env, id), observed);
        return;
    }
    let manifest = &found.plugin.manifest;
    if found.folder.is_none() || manifest.kinds.iter().all(|kind| kind == "previewer") {
        return;
    }
    let Ok(runtime) = session(env, &found, &mut observed) else {
        return;
    };
    let result = runtime
        .update_settings(|| saved_settings(env, &found).map(|settings| plugins::greeting(manifest, Some(settings))))
        .map_err(|e| start_failure(manifest, e));
    if let Err(error) = result
        && error.code != "busy"
        && !matches!(error.detail.as_str(), "plugin stopped" | "plugin busy") {
            let key = key(env, id);
            let removed = if_current(&key, observed, |held| {
                held.record_start(env, &found, Err(error));
                held.stop(&key)
            }).flatten();
            if let Some(runtime) = removed {
                runtime.shutdown();
            }
        }
}

#[path = "tailscale_section.rs"]
mod tailscale_section;

#[path = "pluginruntime_wire.rs"]
mod replies;
pub(super) use replies::{refusal, reply_stream, set_event_sink};

#[cfg(test)]
#[path = "pluginruntime_shutdown_tests.rs"]
pub(super) mod shutdown_tests;

#[cfg(test)]
#[path = "pluginruntime_sibling_tests.rs"]
mod sibling_tests;
