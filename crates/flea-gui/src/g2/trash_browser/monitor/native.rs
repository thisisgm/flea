use super::{Heard, Monitor, Source, Started};
use flea::ui_logic_trash_browser::monitor::native::{Stop, Watch};
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

pub(super) struct Running {
    stop: Stop,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.wake();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) fn start() -> Started {
    let home = flea::userfile::data_home().map_err(io::Error::other)?;
    start_with(home.join("Trash"), File::open("/proc/self/mountinfo")?)
}

fn start_with(home: PathBuf, mounts: File) -> Started {
    let (mut watch, stop, count) = Watch::open(home, mounts)?;
    let (heard, receiver) = async_channel::unbounded();
    let _ = heard.try_send(Heard::Count(count));
    let worker = thread::Builder::new()
        .name("flea-trash".into())
        .spawn(move || loop {
            match watch.next_count() {
                Ok(Some(count)) => {
                    if heard.try_send(Heard::Changed).is_err()
                        || heard.try_send(Heard::Count(count)).is_err()
                    {
                        return;
                    }
                }
                Ok(None) => return,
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
                    worker: Some(worker),
                },
            },
        },
        receiver,
    ))
}

#[cfg(test)]
mod tests;
