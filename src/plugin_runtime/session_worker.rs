//! Drive the child on demand and update its greeting before serving work.
use super::{
    Call, Config, Event, Greeting, Json, Message, PendingSettings, Reply, SettingsGen, Stop,
};
use crate::plugin_runtime::{process::Process, protocol};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn work(
    mut config: Config,
    requests: mpsc::Receiver<Message>,
    exits: mpsc::SyncSender<Message>,
    stop: Arc<Stop>,
    failure: Arc<Mutex<Option<String>>>,
    pending_settings: Arc<PendingSettings>,
) {
    // A failed child restarts only when the owner sends another request.
    let mut process: Option<Process> = None;
    let mut applied_gen: SettingsGen = 0;
    let mut last_use = Instant::now();
    while !stop.is_set() {
        if process.as_mut().is_some_and(Process::exited) {
            process = None;
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some("plugin exited".into());
        }
        if process.is_some() && last_use.elapsed() >= config.idle_timeout {
            process = None;
        }
        let pending = pending_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some((generation, settings)) = pending.filter(|(r#gen, _)| *r#gen > applied_gen) {
            applied_gen = generation;
            if let Err(error) = sync_greeting(&mut config, &mut process, settings, &stop) {
                *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(error);
            }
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
        // A queued call may arrive before the wake from the exiting child.
        if process.as_mut().is_some_and(Process::exited) {
            process = None;
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some("plugin exited".into());
        }
        let refresh_only = matches!(
            &call.greeting,
            Greeting::Sync { refresh_only: true, .. }
        );
        let (result, answer) = serve(
            &mut config,
            &mut process,
            call,
            expected,
            &exits,
            &stop,
            &mut applied_gen,
        );
        if result.is_err() {
            process = None;
        }
        if !refresh_only || result.is_err() {
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = result.as_ref().err().cloned();
        }
        if !refresh_only {
            last_use = Instant::now();
        }
        send(
            &answer,
            Event::Finished(result),
            Instant::now() + Duration::from_secs(1),
            &stop,
        );
    }
}

fn serve(
    config: &mut Config,
    process: &mut Option<Process>,
    call: Call,
    expected: Option<&str>,
    exits: &mpsc::SyncSender<Message>,
    stop: &Arc<Stop>,
    applied_gen: &mut SettingsGen,
) -> (Result<Reply, String>, mpsc::SyncSender<Event>) {
    let Call {
        mut message,
        greeting,
        generation,
        answer,
    } = call;
    let result = (|| {
        let mut retire = false;
        match greeting {
            Greeting::Keep => {}
            Greeting::Replace(hello) => {
                if generation <= *applied_gen {
                    return Ok(empty_reply());
                }
                *applied_gen = generation;
                config.hello = hello;
                message = Some(settings_message(&config.hello)?);
                retire = process.is_some();
            }
            Greeting::Sync {
                settings,
                refresh_only,
            } => {
                if generation > *applied_gen {
                    *applied_gen = generation;
                    sync_greeting(config, process, settings, stop)?;
                }
                if refresh_only {
                    return Ok(empty_reply());
                }
                if let Some(request) = &mut message {
                    sync_run_settings(request, &config.hello);
                }
            }
        }
        if process.is_none() {
            let child = Process::start(config, stop)?;
            watch_exit(child.id(), exits.clone());
            *process = Some(child);
        }
        let result = exchange(
            process.as_mut().unwrap(),
            message.as_ref(),
            expected,
            config,
            stop,
            Some(&answer),
        );
        if retire {
            *process = None;
        }
        result
    })();
    (result, answer)
}

fn sync_greeting(
    config: &mut Config,
    process: &mut Option<Process>,
    settings: Json,
    stop: &Stop,
) -> Result<(), String> {
    let Json::Obj(hello) = &mut config.hello else {
        return Err("missing plugin greeting".into());
    };
    let Some((_, current)) = hello.iter_mut().find(|(key, _)| key == "settings") else {
        return Err("missing plugin settings".into());
    };
    if *current != settings {
        *current = settings;
        if let Some(mut child) = process.take() {
            let message = settings_message(&config.hello)?;
            exchange(&mut child, Some(&message), Some("done"), config, stop, None)?;
        }
    }
    Ok(())
}

// A newer queued refresh may already have replaced this call's settings.
fn sync_run_settings(request: &mut Json, hello: &Json) {
    if request.get("op").and_then(Json::as_str) != Some("run") {
        return;
    }
    let (Json::Obj(fields), Some(saved)) = (request, hello.get("settings")) else {
        return;
    };
    if let Some((_, settings)) = fields.iter_mut().find(|(key, _)| key == "settings") {
        settings.clone_from(saved);
    }
}

fn settings_message(hello: &Json) -> Result<Json, String> {
    let settings = hello.get("settings").ok_or("missing plugin settings")?;
    Ok(Json::Obj(vec![
        ("op".into(), Json::Str("settings".into())),
        ("settings".into(), settings.clone()),
    ]))
}

fn empty_reply() -> Reply {
    Reply {
        message: Json::Null,
        progress: Vec::new(),
    }
}

// With no child the worker sleeps until asked; with one, until its idle deadline.
pub(crate) fn patience(live: bool, idle: Duration, used: Duration) -> Option<Duration> {
    live.then(|| idle.saturating_sub(used))
}

// A parked thread wakes the worker at child exit, with the idle deadline as a fallback.
fn watch_exit(pid: u32, wake: mpsc::SyncSender<Message>) {
    let _ = thread::Builder::new()
        .name("flea-plugin-exit".into())
        .spawn(move || {
            crate::plugin_runtime::process::wait_exit(pid);
            let _ = wake.try_send(Message::Wake);
        });
}

fn exchange(
    process: &mut Process,
    request: Option<&Json>,
    expected: Option<&str>,
    config: &Config,
    stop: &Stop,
    events: Option<&mpsc::SyncSender<Event>>,
) -> Result<Reply, String> {
    let Some(request) = request else {
        return Ok(empty_reply());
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
        if events.is_some_and(|events| {
            !send(events, Event::Progress(message.clone()), deadline, stop)
        }) {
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
