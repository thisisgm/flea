//! A folder watch without a kernel facility: compares the folder's own modification time now and then.
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

pub struct PollWatch {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl PollWatch {
    pub fn start(
        dir: &Path,
        every: Duration,
        mut changed: impl FnMut() + Send + 'static,
    ) -> Option<Self> {
        let (stop, stopped) = channel();
        let dir = dir.to_path_buf();
        let stamp = move || dir.metadata().and_then(|meta| meta.modified()).ok();
        // Taken before the thread starts, so nothing between the two goes unseen.
        let mut last = stamp();
        let thread = std::thread::Builder::new()
            .name("flea-watch".into())
            .spawn(move || {
                while stopped.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
                    let now = stamp();
                    if now != last {
                        last = now;
                        changed();
                    }
                }
            });
        Some(Self {
            stop: Some(stop),
            thread: Some(thread.ok()?),
        })
    }
}

impl Drop for PollWatch {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
