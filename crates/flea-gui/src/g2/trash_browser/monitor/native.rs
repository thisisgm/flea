use super::{Heard, Monitor, Refresh, Source, Started};
use async_channel::Sender;
use flea::ui_logic_trash_browser::monitor::native::{Next, Stop, Watch};
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

struct Handover {
    stopped: bool,
    fallback: Option<Monitor>,
}

pub(super) struct Running {
    stop: Stop,
    handed: Arc<Mutex<Handover>>,
    worker: Option<JoinHandle<()>>,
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
        drop(fallback);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) fn start() -> Started {
    let home = flea::userfile::data_home().map_err(io::Error::other)?;
    start_with(
        home.join("Trash"),
        File::open("/proc/self/mountinfo")?,
        |heard| Monitor::start_gio_into(Refresh::Changed, heard),
    )
}

fn hand_over(
    shared: &Mutex<Handover>,
    heard: Sender<Heard>,
    fallback: impl FnOnce(Sender<Heard>) -> io::Result<Monitor>,
) {
    if heard.is_closed()
        || shared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stopped
    {
        return;
    }
    let Ok(monitor) = fallback(heard.clone()) else {
        let _ = heard.try_send(Heard::Failed("trash.monitor.watch_failed"));
        return;
    };
    let mut handed = shared.lock().unwrap_or_else(|error| error.into_inner());
    if handed.stopped {
        drop(handed);
        drop(monitor);
    } else {
        handed.fallback = Some(monitor);
    }
}

fn start_with(
    home: PathBuf,
    mounts: File,
    fallback: impl FnOnce(Sender<Heard>) -> io::Result<Monitor> + Send + 'static,
) -> Started {
    let (mut watch, stop, count) = Watch::open(home, mounts)?;
    let (heard, receiver) = async_channel::unbounded();
    let _ = heard.try_send(Heard::Count(count));
    let handed = Arc::new(Mutex::new(Handover {
        stopped: false,
        fallback: None,
    }));
    let shared = Arc::clone(&handed);
    let worker = thread::Builder::new()
        .name("flea-trash".into())
        .spawn(move || loop {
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
                    hand_over(&shared, heard, fallback);
                    return;
                }
                Ok(Next::Stopped) => return,
                Err(_) => {
                    let _ = heard.try_send(Heard::Failed("trash.monitor.watch_failed"));
                    return;
                }
            }
        })?;
    Ok((
        Monitor {
            source: Source::Native {
                _running: Running {
                    stop,
                    handed,
                    worker: Some(worker),
                },
            },
        },
        receiver,
    ))
}

#[cfg(test)]
mod tests;
