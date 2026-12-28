use super::stop::{Stop, WakeBell};
use crate::jsondoc::Json;
use crate::ui_logic_plugin_settings::manifest::{self, Manifest};
use std::fs::File;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub type StartupLock = Arc<dyn Fn() -> Result<File, String> + Send + Sync>;
pub type EventSink = Arc<dyn Fn(Json) + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    pub folder: PathBuf,
    pub identity: String,
    pub revision: String,
    pub startup_lock: Option<StartupLock>,
    pub on_event: Option<EventSink>,
    pub manifest: Manifest,
    pub hello: Json,
    pub ready_timeout: Duration,
    pub request_timeout: Duration,
    pub idle_timeout: Duration,
}

impl Config {
    pub(super) fn entry(&self) -> Result<PathBuf, String> {
        if !manifest::is_inner_path(&self.manifest.run) {
            return Err("unsafe plugin entry".into());
        }
        let base = self.folder.canonicalize().map_err(|e| e.to_string())?;
        let path = base
            .join(&self.manifest.run)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        let exec_ok = meta.permissions().mode() & 0o111 != 0;
        #[cfg(not(unix))]
        let exec_ok = true;
        if !path.starts_with(&base) || !meta.is_file() || !exec_ok {
            return Err("plugin entry must be an executable inside its folder".into());
        }
        Ok(path)
    }
}

#[derive(Debug)]
pub struct Reply {
    pub message: Json,
    /// Only the latest update is retained. Streaming callbacks receive every frame.
    pub progress: Vec<Json>,
}

struct Call {
    message: Option<Json>,
    greeting: Greeting,
    generation: SettingsGen,
    answer: mpsc::SyncSender<Event>,
}

type SettingsGen = u64;
type PendingSettings = Mutex<Option<(SettingsGen, Json)>>;

enum Greeting {
    Keep,
    Replace(Json),
    Sync { settings: Json, refresh_only: bool },
}

// Wake only makes the worker look again at stop, child exit and the idle deadline.
enum Message {
    Call(Call),
    Wake,
}

enum Event {
    Progress(Json, Instant),
    Finished(Result<Reply, String>),
}

struct Inner {
    folder: PathBuf,
    identity: String,
    revision: String,
    requests: mpsc::SyncSender<Message>,
    wake: Arc<WakeBell>,
    stop: Arc<Stop>,
    busy: AtomicBool,
    failure: Arc<Mutex<Option<String>>>,
    pending_settings: Arc<PendingSettings>,
    settings_gen: AtomicU64,
    worker: Mutex<Option<JoinHandle<()>>>,
    timeout: Duration,
}

#[derive(Clone)]
pub struct Runtime(Arc<Inner>);

impl Runtime {
    pub fn new(config: Config) -> Self {
        let (requests, receive) = mpsc::sync_channel(1);
        let wake = Arc::new(WakeBell::new());
        let stop = Arc::new(Stop::new());
        let failure = Arc::new(Mutex::new(None));
        let stopped = stop.clone();
        let failed = failure.clone();
        let timeout = config.ready_timeout + config.request_timeout + Duration::from_secs(1);
        let exits = requests.clone();
        let exit_wake = wake.clone();
        let pending_settings = Arc::new(Mutex::new(None));
        let pending = pending_settings.clone();
        let folder = config.folder.clone();
        let identity = config.identity.clone();
        let revision = config.revision.clone();
        let worker = thread::spawn(move || {
            work(config, receive, exits, exit_wake, stopped, failed, pending)
        });
        Self(Arc::new(Inner {
            folder,
            identity,
            revision,
            requests,
            wake,
            stop,
            failure,
            pending_settings,
            settings_gen: AtomicU64::new(0),
            busy: AtomicBool::new(false),
            worker: Mutex::new(Some(worker)),
            timeout,
        }))
    }

    pub fn ensure_ready(&self) -> Result<(), String> {
        self.call(None, || Ok(Greeting::Keep), &mut |_| {})
            .map(|_| ())
    }

    pub fn request(&self, message: Json) -> Result<Reply, String> {
        self.call(Some(message), || Ok(Greeting::Keep), &mut |_| {})
    }

    /// Delivers saved settings and refreshes the greeting for any subsequent spawn.
    pub fn update_settings(
        &self,
        load_hello: impl FnOnce() -> Result<Json, String>,
    ) -> Result<(), String> {
        self.call(None, || load_hello().map(Greeting::Replace), &mut |_| {})
            .map(|_| ())
    }

    /// Applies the host's latest saved settings before handling an operation.
    pub fn call_with_settings(
        &self,
        message: Option<Json>,
        load_settings: impl FnOnce() -> Result<Json, String>,
        progress: &mut dyn FnMut(Json),
    ) -> Result<Reply, String> {
        self.call(
            message,
            || {
                Ok(Greeting::Sync {
                    settings: load_settings()?,
                    refresh_only: false,
                })
            },
            progress,
        )
    }

    /// Updates an existing child or caches its next greeting while the child is idle.
    pub fn refresh_settings(
        &self,
        load_settings: impl FnOnce() -> Result<Json, String>,
    ) -> Result<(), String> {
        self.call(
            None,
            || {
                Ok(Greeting::Sync {
                    settings: load_settings()?,
                    refresh_only: true,
                })
            },
            &mut |_| {},
        )
        .map(|_| ())
    }

    pub fn request_stream(
        &self,
        message: Json,
        progress: &mut dyn FnMut(Json),
    ) -> Result<Reply, String> {
        self.call(Some(message), || Ok(Greeting::Keep), progress)
    }

    pub fn folder(&self) -> &std::path::Path {
        &self.0.folder
    }

    pub fn identity(&self) -> &str {
        &self.0.identity
    }

    pub fn revision(&self) -> &str {
        &self.0.revision
    }

    pub fn failure(&self) -> Option<String> {
        self.0
            .failure
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    // A stopped session never answers again; its owner drops it and starts a fresh one.
    pub fn is_stopped(&self) -> bool {
        self.0.stop.is_set()
    }

    fn begin_call(
        &self,
        prepare: impl FnOnce() -> Result<Greeting, String>,
    ) -> Result<Option<(Greeting, SettingsGen)>, String> {
        if self.0.stop.is_set() {
            return Err("plugin stopped".into());
        }
        let mut pending = self
            .0
            .pending_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        // Read saved settings in the same order that we stamp them.
        let greeting = prepare()?;
        if matches!(&greeting, Greeting::Replace(hello) if hello.get("settings").is_none()) {
            return Err("missing plugin settings".into());
        }
        let next_gen = || self.0.settings_gen.fetch_add(1, Ordering::Relaxed) + 1;
        if self.0.busy.swap(true, Ordering::AcqRel) {
            let settings = match greeting {
                Greeting::Replace(hello) => hello.get("settings").cloned(),
                Greeting::Sync {
                    settings,
                    refresh_only: true,
                } => Some(settings),
                _ => None,
            }
            .ok_or("plugin busy")?;
            *pending = Some((next_gen(), settings));
            self.0.wake();
            return Ok(None);
        }
        let generation = if matches!(greeting, Greeting::Keep) {
            0
        } else {
            pending.take();
            next_gen()
        };
        Ok(Some((greeting, generation)))
    }

    fn call(
        &self,
        message: Option<Json>,
        prepare: impl FnOnce() -> Result<Greeting, String>,
        progress: &mut dyn FnMut(Json),
    ) -> Result<Reply, String> {
        let Some((greeting, generation)) = self.begin_call(prepare)? else {
            return Ok(Reply {
                message: Json::Null,
                progress: Vec::new(),
            });
        };
        self.finish_call(message, greeting, generation, progress)
    }

    fn finish_call(
        &self,
        message: Option<Json>,
        greeting: Greeting,
        generation: SettingsGen,
        progress: &mut dyn FnMut(Json),
    ) -> Result<Reply, String> {
        let timeout = if matches!(
            &greeting,
            Greeting::Sync {
                refresh_only: false,
                ..
            }
        ) {
            self.0.timeout * 2
        } else {
            self.0.timeout
        };
        let (answer, response) = mpsc::sync_channel(8);
        let result = self
            .0
            .requests
            // A queued wake drains at once and busy keeps a second call out, so this never parks long.
            .send(Message::Call(Call {
                message,
                greeting,
                generation,
                answer,
            }))
            .inspect(|_| self.0.wake.ring())
            .map_err(|_| "plugin stopped".to_string())
            .and_then(|_| {
                let mut deadline = Instant::now() + timeout;
                loop {
                    match response.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    {
                        Ok(Event::Progress(message, until)) => {
                            // Allow the worker time to report a stall at its own deadline.
                            deadline = deadline.max(until + Duration::from_secs(1));
                            progress(message);
                        }
                        Ok(Event::Finished(result)) => return result,
                        Err(error) => {
                            let stopped = self.0.stop.set();
                            return Err(match (stopped, error) {
                                (true, _) => "plugin stopped",
                                (false, mpsc::RecvTimeoutError::Disconnected) => {
                                    "plugin worker disconnected"
                                }
                                (false, mpsc::RecvTimeoutError::Timeout) => {
                                    "plugin worker timed out"
                                }
                            }
                            .to_string());
                        }
                    }
                }
            });
        self.0.busy.store(false, Ordering::Release);
        result
    }

    pub fn shutdown(&self) {
        self.0.stop.set();
        self.0.wake();
        self.0.join();
    }
}

impl Inner {
    fn wake(&self) {
        let _ = self.requests.try_send(Message::Wake);
        self.wake.ring();
    }

    fn join(&self) {
        if let Some(worker) = self.worker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let deadline = Instant::now() + Duration::from_secs(1);
            while !worker.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop.set();
        self.wake();
        self.join();
    }
}

#[path = "session_worker.rs"]
mod worker;
#[cfg(test)]
pub(super) use worker::patience;
use worker::work;

#[cfg(test)]
#[path = "session_call_tests.rs"]
mod call_tests;
