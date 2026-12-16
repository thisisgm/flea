use super::{process::Process, protocol, stop::Stop};
use crate::jsondoc::Json;
use crate::ui_logic_plugin_settings::manifest::{self, Manifest};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Config {
    pub folder: PathBuf,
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
        if !path.starts_with(&base) || !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
            return Err("plugin entry must be an executable inside its folder".into());
        }
        Ok(path)
    }
}

#[derive(Debug)]
pub struct Reply {
    pub message: Json,
    pub progress: Vec<Json>,
}

struct Call {
    message: Option<Json>,
    hello: Option<Json>,
    answer: mpsc::SyncSender<Event>,
}

// Wake only makes the worker look again at stop, child exit and the idle deadline.
enum Message {
    Call(Call),
    Wake,
}

enum Event {
    Progress(Json),
    Finished(Result<Reply, String>),
}

struct Inner {
    requests: mpsc::SyncSender<Message>,
    stop: Arc<Stop>,
    busy: AtomicBool,
    failure: Arc<Mutex<Option<String>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    timeout: Duration,
}

#[derive(Clone)]
pub struct Runtime(Arc<Inner>);

impl Runtime {
    pub fn new(config: Config) -> Self {
        let (requests, receive) = mpsc::sync_channel(1);
        let stop = Arc::new(Stop::new());
        let failure = Arc::new(Mutex::new(None));
        let stopped = stop.clone();
        let failed = failure.clone();
        let timeout = config.ready_timeout + config.request_timeout + Duration::from_secs(1);
        let exits = requests.clone();
        let worker = thread::spawn(move || work(config, receive, exits, stopped, failed));
        Self(Arc::new(Inner {
            requests,
            stop,
            failure,
            busy: AtomicBool::new(false),
            worker: Mutex::new(Some(worker)),
            timeout,
        }))
    }

    pub fn ensure_ready(&self) -> Result<(), String> {
        self.call(None, None, &mut |_| {}).map(|_| ())
    }

    pub fn request(&self, message: Json) -> Result<Reply, String> {
        self.call(Some(message), None, &mut |_| {})
    }

    /// Delivers saved settings and refreshes the greeting for any subsequent spawn.
    pub fn update_settings(&self, hello: Json) -> Result<(), String> {
        let settings = hello
            .get("settings")
            .ok_or("missing plugin settings")?
            .clone();
        let message = Json::Obj(vec![
            ("op".into(), Json::Str("settings".into())),
            ("settings".into(), settings),
        ]);
        self.call(Some(message), Some(hello), &mut |_| {})
            .map(|_| ())
    }

    pub fn request_stream(
        &self,
        message: Json,
        progress: &mut dyn FnMut(Json),
    ) -> Result<Reply, String> {
        self.call(Some(message), None, progress)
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

    fn call(
        &self,
        message: Option<Json>,
        hello: Option<Json>,
        progress: &mut dyn FnMut(Json),
    ) -> Result<Reply, String> {
        if self.0.stop.is_set() {
            return Err("plugin stopped".into());
        }
        if self.0.busy.swap(true, Ordering::AcqRel) {
            return Err("plugin busy".into());
        }
        let (answer, response) = mpsc::sync_channel(8);
        let result = self
            .0
            .requests
            // A queued wake drains at once and busy keeps a second call out, so this never parks long.
            .send(Message::Call(Call {
                message,
                hello,
                answer,
            }))
            .map_err(|_| "plugin stopped".to_string())
            .and_then(|_| {
                let deadline = Instant::now() + self.0.timeout;
                loop {
                    match response.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    {
                        Ok(Event::Progress(message)) => progress(message),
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

fn work(
    mut config: Config,
    requests: mpsc::Receiver<Message>,
    exits: mpsc::SyncSender<Message>,
    stop: Arc<Stop>,
    failure: Arc<Mutex<Option<String>>>,
) {
    // No restart budget: the owner marks a plugin failed on its first failure, so only a new request starts it again.
    let mut process: Option<Process> = None;
    let mut last_use = Instant::now();
    while !stop.is_set() {
        if process.as_mut().is_some_and(Process::exited) {
            process = None;
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some("plugin exited".into());
        }
        if process.is_some() && last_use.elapsed() >= config.idle_timeout {
            process = None;
        }
        // Sleeps until a request, a child exit, a stop or the idle deadline; no periodic tick.
        let next = match patience(process.is_some(), config.idle_timeout, last_use.elapsed()) {
            Some(left) => match requests.recv_timeout(left) {
                Ok(next) => next,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match requests.recv() {
                Ok(next) => next,
                Err(_) => break,
            },
        };
        let Message::Call(call) = next else {
            continue;
        };
        if stop.is_set() {
            break;
        }
        let expected = match call
            .message
            .as_ref()
            .map(|r| protocol::operation(&config.manifest, r))
            .transpose()
        {
            Ok(expected) => expected,
            Err(error) => {
                send(
                    &call.answer,
                    Event::Finished(Err(error)),
                    Instant::now() + Duration::from_secs(1),
                    &stop,
                );
                continue;
            }
        };
        // A wake can still be queued behind this call, so a child that died meanwhile is dropped first.
        if process.as_mut().is_some_and(Process::exited) {
            process = None;
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some("plugin exited".into());
        }
        let stop_after_settings = if let Some(hello) = call.hello {
            config.hello = hello;
            // A session that was already live is retired after the settings exchange.
            process.is_some()
        } else {
            false
        };
        let started = if process.is_none() {
            Process::start(&config, &stop).map(|p| {
                watch_exit(p.id(), exits.clone());
                process = Some(p);
            })
        } else {
            Ok(())
        };
        let result = started.and_then(|_| {
            exchange(
                process.as_mut().unwrap(),
                call.message.as_ref(),
                expected,
                &config,
                &stop,
                &call.answer,
            )
        });
        if stop_after_settings || result.is_err() {
            process = None;
        }
        *failure.lock().unwrap_or_else(|p| p.into_inner()) = result.as_ref().err().cloned();
        last_use = Instant::now();
        send(
            &call.answer,
            Event::Finished(result),
            Instant::now() + Duration::from_secs(1),
            &stop,
        );
    }
}

// With no child the worker sleeps until asked; with one, until its idle deadline.
pub(super) fn patience(live: bool, idle: Duration, used: Duration) -> Option<Duration> {
    live.then(|| idle.saturating_sub(used))
}

// One parked thread per live child posts a wake when it exits; a failed spawn falls back to the idle deadline.
fn watch_exit(pid: u32, wake: mpsc::SyncSender<Message>) {
    let _ = thread::Builder::new()
        .name("flea-plugin-exit".into())
        .spawn(move || {
            super::process::wait_exit(pid);
            let _ = wake.try_send(Message::Wake);
        });
}

fn exchange(
    process: &mut Process,
    request: Option<&Json>,
    expected: Option<&str>,
    config: &Config,
    stop: &Stop,
    events: &mpsc::SyncSender<Event>,
) -> Result<Reply, String> {
    let Some(request) = request else {
        return Ok(Reply {
            message: Json::Null,
            progress: Vec::new(),
        });
    };
    let deadline = Instant::now() + config.request_timeout;
    process.write(request, deadline, stop)?;
    let mut progress = Vec::new();
    let mut progress_bytes = 0;
    loop {
        let message = process.read(deadline, stop)?;
        if protocol::response(&message, expected.unwrap_or("done"))? {
            return Ok(Reply { message, progress });
        }
        progress_bytes += crate::ui_logic_plugin_settings::wire::compact(&message).len();
        if progress.len() == protocol::MAX_PROGRESS || progress_bytes > protocol::MAX_PROGRESS_BYTES
        {
            return Err("too many plugin progress messages".into());
        }
        if !send(events, Event::Progress(message.clone()), deadline, stop) {
            return Err("plugin progress consumer stopped".into());
        }
        progress.push(message);
    }
}

fn send(
    events: &mpsc::SyncSender<Event>,
    mut event: Event,
    deadline: Instant,
    stop: &Stop,
) -> bool {
    loop {
        match events.try_send(event) {
            Ok(()) => return true,
            Err(mpsc::TrySendError::Disconnected(_)) => return false,
            Err(mpsc::TrySendError::Full(held)) => event = held,
        }
        if stop.is_set() || Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
#[path = "session_call_tests.rs"]
mod call_tests;
