//! Drive the child on demand and update its greeting before serving work.
use super::{
    Call, Config, Event, EventSink, Greeting, Json, Message, PendingSettings, Reply, SettingsGen,
    Stop, WakeBell,
};
use crate::plugin_runtime::{process::Process, protocol};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn work(
    mut config: Config,
    requests: mpsc::Receiver<Message>,
    exits: mpsc::SyncSender<Message>,
    wake: Arc<WakeBell>,
    stop: Arc<Stop>,
    failure: Arc<Mutex<Option<String>>>,
    pending_settings: Arc<PendingSettings>,
) {
    // A failed child restarts only when the owner sends another request.
    let mut process: Option<Process> = None;
    let mut applied_gen: SettingsGen = 0;
    let mut last_use = Instant::now();
    let mut limiter = InvalidationLimiter::new(Instant::now());
    let mut subscribed = false;
    let watches_events = config.manifest.block("emblems").is_some() && config.on_event.is_some();
    while !stop.is_set() {
        if process.as_mut().is_some_and(Process::exited) {
            process = None;
            subscribed = false;
            limiter = InvalidationLimiter::new(Instant::now());
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some("plugin exited".into());
            if watches_events && !stop.is_set() {
                notify_stopped(config.on_event.as_ref(), "plugin exited");
            }
        }
        if process.is_some()
            && !(watches_events && subscribed)
            && last_use.elapsed() >= config.idle_timeout
        {
            process = None;
            subscribed = false;
        }
        let pending = pending_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some((generation, settings)) = pending.filter(|(r#gen, _)| *r#gen > applied_gen) {
            applied_gen = generation;
            if let Err(error) =
                sync_greeting(&mut config, &mut process, settings, &stop, &mut limiter)
            {
                *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(error.clone());
                if watches_events && !stop.is_set() {
                    notify_stopped(config.on_event.as_ref(), &error);
                }
            }
            if process.is_none() {
                subscribed = false;
            }
        }
        // Sleeps until a request, a child exit, a stop, an emblem invalidation, or the idle deadline; no periodic tick.
        let next = if watches_events && let Some(child) = process.as_mut() {
            limiter.flush_due(Instant::now(), config.on_event.as_ref());
            wake.drain();
            match requests.try_recv() {
                Ok(next) => next,
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {
                    let now = Instant::now();
                    let idle_left = if subscribed {
                        None
                    } else {
                        match patience(true, config.idle_timeout, last_use.elapsed()) {
                            Some(left) if left.is_zero() => continue,
                            other => other,
                        }
                    };
                    let window_left = limiter.next_window(now);
                    let wait_for = match (idle_left, window_left) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (Some(a), None) | (None, Some(a)) => Some(a),
                        (None, None) => None,
                    };
                    if limiter.is_throttled(now) {
                        stop.wait_idle(-1, wake.read_fd(), wait_for);
                        continue;
                    }
                    let readable = child.has_buffered()
                        || stop
                            .wait_idle(child.output_fd(), wake.read_fd(), wait_for)
                            .0;
                    if readable && !stop.is_set() {
                        let deadline = Instant::now() + Duration::from_millis(250);
                        match child
                            .read("invalidate", deadline, &stop)
                            .and_then(|(msg, _)| protocol::invalidation(&msg).map(|_| msg))
                        {
                            Ok(msg) => {
                                limiter.record(msg, Instant::now(), config.on_event.as_ref());
                            }
                            Err(error) => {
                                process = None;
                                subscribed = false;
                                limiter = InvalidationLimiter::new(Instant::now());
                                *failure.lock().unwrap_or_else(|p| p.into_inner()) =
                                    Some(error.clone());
                                if !stop.is_set() {
                                    notify_stopped(config.on_event.as_ref(), &error);
                                }
                            }
                        }
                    }
                    continue;
                }
            }
        } else {
            match patience(process.is_some(), config.idle_timeout, last_use.elapsed()) {
                Some(left) => match requests.recv_timeout(left) {
                    Ok(next) => next,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                },
                None => match requests.recv() {
                    Ok(next) => next,
                    Err(_) => break,
                },
            }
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
            subscribed = false;
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some("plugin exited".into());
        }
        let refresh_only = matches!(
            &call.greeting,
            Greeting::Sync {
                refresh_only: true,
                ..
            }
        );
        let is_emblems = call
            .message
            .as_ref()
            .and_then(|m| m.get("op"))
            .and_then(Json::as_str)
            == Some("emblems");
        let (result, answer) = serve(
            &mut config,
            &mut process,
            call,
            expected,
            (&exits, &wake),
            &stop,
            &mut applied_gen,
            &mut limiter,
        );
        if result.is_err() || process.is_none() {
            process = None;
            subscribed = false;
        } else if watches_events && is_emblems {
            subscribed = true;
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

#[allow(clippy::too_many_arguments)]
fn serve(
    config: &mut Config,
    process: &mut Option<Process>,
    call: Call,
    expected: Option<&str>,
    exits: (&mpsc::SyncSender<Message>, &Arc<WakeBell>),
    stop: &Arc<Stop>,
    applied_gen: &mut SettingsGen,
    limiter: &mut InvalidationLimiter,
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
                    sync_greeting(config, process, settings, stop, limiter)?;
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
            watch_exit(child.id(), exits.0.clone(), exits.1.clone());
            *process = Some(child);
        }
        let result = exchange(
            process.as_mut().unwrap(),
            message.as_ref(),
            expected,
            config,
            stop,
            Some(&answer),
            limiter,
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
    limiter: &mut InvalidationLimiter,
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
            exchange(
                &mut child,
                Some(&message),
                Some("done"),
                config,
                stop,
                None,
                limiter,
            )?;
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
fn watch_exit(pid: u32, wake: mpsc::SyncSender<Message>, bell: Arc<WakeBell>) {
    let _ = thread::Builder::new()
        .name("flea-plugin-exit".into())
        .spawn(move || {
            crate::plugin_runtime::process::wait_exit(pid);
            let _ = wake.try_send(Message::Wake);
            bell.ring();
        });
}

fn notify_stopped(sink: Option<&EventSink>, error: &str) {
    if let Some(sink) = sink {
        sink(Json::Obj(vec![
            ("op".into(), Json::Str("stopped".into())),
            ("error".into(), Json::Str(error.into())),
        ]));
    }
}

#[path = "exchange.rs"]
mod transfer;
use transfer::{exchange, send, InvalidationLimiter};
