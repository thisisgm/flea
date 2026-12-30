//! The renames, transfers and deletes a place's plugin is asked for, kept beside its pane's commands.
use super::place_model::*;
use flea::jsondoc::Json;
use std::sync::atomic::{AtomicU64, Ordering};

/// The first id of a place's own transfer, far past any job number the pane's backend counts to.
pub(crate) const FIRST_TRANSFER: u64 = 1 << 40;
static NEXT: AtomicU64 = AtomicU64::new(FIRST_TRANSFER);

pub(super) fn next_id() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What the operations card is told about one copy or move.
pub(super) struct Transfer {
    pub id: u64,
    name: String,
    count: usize,
    moving: bool,
}

impl Transfer {
    pub fn new(paths: &[String], moving: bool) -> Self {
        let first = paths.first().map_or("", String::as_str);
        Self {
            id: next_id(),
            name: first.rsplit('/').next().unwrap_or(first).into(),
            count: paths.len(),
            moving,
        }
    }

    pub fn started(&self) -> Json {
        object(&[
            ("t", string("transferstarted")),
            ("id", number(self.id)),
            ("n", number(self.count)),
            ("moving", Json::Bool(self.moving)),
        ])
    }

    pub fn done(&self) -> Json {
        self.ended(self.count, 0, false)
    }

    /// The plugin does not say what landed before the stop, so the line counts nothing.
    pub fn cancelled(&self) -> Json {
        self.ended(0, 0, true)
    }

    /// A plugin refuses the whole request, so its reason is said once, on the first item.
    pub fn failed(&self, reason: &str) -> Vec<Json> {
        let item = object(&[
            ("t", string("transferitem")),
            ("id", number(self.id)),
            ("index", number(0)),
            ("name", string(&self.name)),
            ("ok", Json::Bool(false)),
            ("err", string(reason)),
        ]);
        vec![item, self.ended(0, self.count, false)]
    }

    fn ended(&self, ok: usize, failed: usize, cancelled: bool) -> Json {
        object(&[
            ("t", string("transferdone")),
            ("id", number(self.id)),
            ("ok", number(ok)),
            ("failed", number(failed)),
            ("skipped", number(0)),
            ("cancelled", Json::Bool(cancelled)),
        ])
    }
}

struct Job {
    id: u64,
    plugin: String,
    /// The plugin has the request, so only stopping the plugin ends it.
    asked: bool,
    stopping: bool,
    /// Dropped by a cancel, which wakes the job while it waits its turn.
    halt: Option<async_channel::Sender<()>>,
    /// Closed when the job leaves the list, which wakes whatever waits behind it.
    ended: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

/// One place's jobs in the order they were asked. A plugin answers one request at a time, so each waits for the last.
#[derive(Default)]
pub(super) struct Jobs(Vec<Job>);

impl Jobs {
    /// Adds a job, and gives back the channel a cancel closes.
    pub fn add(&mut self, id: u64, plugin: &str) -> async_channel::Receiver<()> {
        let (halt, halted) = async_channel::bounded(1);
        self.0.push(Job {
            id,
            plugin: plugin.into(),
            asked: false,
            stopping: false,
            halt: Some(halt),
            ended: async_channel::bounded(1),
        });
        halted
    }

    /// The job `plugin` must finish before job `id`, or before a listing when `id` is none.
    pub fn ahead(&self, plugin: &str, id: Option<u64>) -> Option<async_channel::Receiver<()>> {
        self.0
            .iter()
            .take_while(|job| Some(job.id) != id)
            .filter(|job| job.plugin == plugin)
            .last()
            .map(|job| job.ended.1.clone())
    }

    /// True when the job may be asked now; a job cancelled while it waited is never asked.
    pub fn ask(&mut self, id: u64) -> bool {
        self.0
            .iter_mut()
            .find(|job| job.id == id && job.halt.is_some())
            .map(|job| job.asked = true)
            .is_some()
    }

    /// The plugin to stop, when it already has the request.
    pub fn cancel(&mut self, id: u64) -> Option<String> {
        let job = self.0.iter_mut().find(|job| job.id == id)?;
        if !job.asked {
            job.halt.take();
            return None;
        }
        if job.stopping || job.halt.is_none() {
            return None;
        }
        job.stopping = true;
        Some(job.plugin.clone())
    }

    pub fn cancel_answered(&mut self, id: u64, stopped: bool) {
        if let Some(job) = self.0.iter_mut().find(|job| job.id == id) {
            job.stopping = false;
            if stopped {
                job.halt.take();
            }
        }
    }

    /// Ends the job and says whether it was cancelled.
    pub fn end(&mut self, id: u64) -> bool {
        let Some(at) = self.0.iter().position(|job| job.id == id) else {
            return false;
        };
        let job = self.0.remove(at);
        job.ended.0.close();
        job.stopping || job.halt.is_none()
    }
}
