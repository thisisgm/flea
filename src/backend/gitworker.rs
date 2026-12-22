// The thread that owns the session and answers one request at a time.
use super::gitwatch::RepoWatch;
use super::{Event, Session};
use crate::json::{field_bool, field_str};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;

pub struct Worker {
    queue: Sender<(String, u64)>,
    epoch: Arc<AtomicU64>,
    target: Option<(String, bool)>,
}

impl Worker {
    pub fn new(replies: crate::backend::events::Sender<Event>) -> Self {
        let (tx, rx) = mpsc::channel::<(String, u64)>();
        let epoch = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&epoch);
        std::thread::spawn(move || {
            let mut session = Session::default();
            let mut watch = RepoWatch::new(replies.clone());
            let mut adopted = None;
            for (line, stamp) in rx {
                let cancelled = || current.load(Ordering::SeqCst) != stamp;
                if !cancelled() && adopted != Some(stamp) {
                    session.leave();
                    adopted = Some(stamp);
                }
                let reply = session.answer_with(&line, &cancelled, &mut watch);
                if replies.send(Event::Git(reply)).is_err() {
                    break;
                }
            }
        });
        Self {
            queue: tx,
            epoch,
            target: None,
        }
    }

    pub fn request(&mut self, line: String) {
        if field_str(&line, "c").as_deref() == Some("gitstatus") {
            let target = (
                field_str(&line, "path").unwrap_or_default(),
                field_bool(&line, "enabled"),
            );
            if self.target.as_ref() != Some(&target) {
                self.epoch.fetch_add(1, Ordering::SeqCst);
                self.target = Some(target);
            }
        }
        let _ = self.queue.send((line, self.epoch.load(Ordering::SeqCst)));
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
}
