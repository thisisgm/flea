use super::{Heard, Monitor, Refresh, Source, Started};
use async_channel::Sender;
use flea::trash_monitor::{Next, Stop, Watch};
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};

struct Handover {
    stopped: bool,
    fallback: Option<Monitor>,
}

pub(super) struct Running {
    stop: Stop,
    handed: Arc<Mutex<Handover>>,
    worker: Thread,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.wake();
        let fallback = {
            let mut handed = self
                .handed
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            handed.stopped = true;
            handed.fallback.take()
        };
        self.worker.unpark();
        drop(fallback);
    }
}

pub(super) fn start() -> Started {
    let home = flea::userfile::data_home().map_err(io::Error::other)?;
    start_with(
        home.join("Trash"),
        File::open("/proc/self/mountinfo")?,
        Monitor::start_gio_into,
    )
}

fn hand_over(
    shared: &Mutex<Handover>,
    heard: Sender<Heard>,
    initial: Refresh,
    fallback: impl FnOnce(Refresh, Sender<Heard>) -> io::Result<Monitor>,
) {
    if heard.is_closed()
        || shared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stopped
    {
        return;
    }
    let result = fallback(initial, heard.clone());
    let mut handed = shared.lock().unwrap_or_else(|error| error.into_inner());
    if handed.stopped {
        return;
    }
    match result {
        Ok(monitor) => handed.fallback = Some(monitor),
        Err(_) => {
            let _ = heard.try_send(Heard::Failed("trash.monitor.watch_failed"));
            return;
        }
    }
    drop(heard);
    // The fallback's death signal follows the thread that spawned it, so this one stays until the monitor goes.
    while !handed.stopped {
        drop(handed);
        thread::park();
        handed = shared.lock().unwrap_or_else(|error| error.into_inner());
    }
}

fn start_with(
    home: PathBuf,
    mounts: File,
    fallback: impl FnOnce(Refresh, Sender<Heard>) -> io::Result<Monitor> + Send + 'static,
) -> Started {
    let stop = Stop::new()?;
    let worker_stop = stop.clone();
    let (heard, receiver) = async_channel::unbounded();
    let handed = Arc::new(Mutex::new(Handover {
        stopped: false,
        fallback: None,
    }));
    let shared = Arc::clone(&handed);
    // Detach the worker so closing Trash never waits for a scan or handover.
    let worker = thread::Builder::new()
        .name("flea-trash".into())
        .spawn(move || {
            let (mut watch, count) = match Watch::open_stoppable(home, mounts, worker_stop) {
                Ok(opened) => opened,
                Err(_) => {
                    hand_over(&shared, heard, Refresh::Initial, fallback);
                    return;
                }
            };
            if heard.try_send(Heard::Count(count)).is_err() {
                return;
            }
            loop {
                match watch.next_count() {
                    Ok(Next::Count(count)) => {
                        if heard.try_send(Heard::Changed).is_err()
                            || heard.try_send(Heard::Count(count)).is_err()
                        {
                            return;
                        }
                    }
                    Ok(Next::Handover) => {
                        drop(watch);
                        hand_over(&shared, heard, Refresh::Changed, fallback);
                        return;
                    }
                    Ok(Next::Stopped) => return,
                    Err(_) => {
                        let _ = heard.try_send(Heard::Failed("trash.monitor.watch_failed"));
                        return;
                    }
                }
            }
        })?;
    Ok((
        Monitor {
            source: Source::Native {
                _running: Running {
                    stop,
                    handed,
                    worker: worker.thread().clone(),
                },
            },
        },
        receiver,
    ))
}

#[cfg(test)]
mod tests;
