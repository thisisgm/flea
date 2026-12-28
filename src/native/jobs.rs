//! Transfers as the status card sees them: what is waiting, running and done, and how to stop one.
use super::tree::Meter;
use super::wire::Out;
use crate::json::escape;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

const MAX_KEPT: usize = 32;
/// Between two progress lines of one job.
const PACE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Waiting,
    Running,
    Failed,
    Done,
}

#[derive(Clone)]
pub struct Job {
    pub id: u64,
    pub moving: bool,
    pub file: String,
    pub target: String,
    pub done: usize,
    pub total: usize,
    pub total_bytes: u64,
    pub state: JobState,
    pub reason: String,
    pub undo: bool,
    pub cancelled: bool,
    pub meter: Arc<Meter>,
    pub started: Option<Instant>,
}

impl Job {
    fn unfinished(&self) -> bool {
        matches!(self.state, JobState::Waiting | JobState::Running)
    }

    fn head(&self) -> String {
        let items = if self.done == 1 { "item" } else { "items" };
        let at = (self.done + 1).min(self.total);
        match (self.state, self.moving) {
            (JobState::Failed, false) => "Copy failed".into(),
            (JobState::Failed, true) => "Move failed".into(),
            (JobState::Waiting, false) => format!("Copy {} items to {}", self.total, self.target),
            (JobState::Waiting, true) => format!("Move {} items to {}", self.total, self.target),
            (JobState::Running, false) => {
                format!("Copying {at} of {} to {}", self.total, self.target)
            }
            (JobState::Running, true) => {
                format!("Moving {at} of {} to {}", self.total, self.target)
            }
            (JobState::Done, false) => format!("Copied {} {items}", self.done),
            (JobState::Done, true) => format!("Moved {} {items}", self.done),
        }
    }

    fn json(&self) -> String {
        let bytes = self.meter.bytes.load(Ordering::Relaxed);
        let rate = match self.started {
            Some(at) if self.state == JobState::Running => {
                (bytes as f64 / at.elapsed().as_secs_f64().max(0.001)) as u64
            }
            _ => 0,
        };
        let left = match self.total_bytes.saturating_sub(bytes).checked_div(rate) {
            Some(left) if self.total_bytes > 0 => left.to_string(),
            _ => "null".into(),
        };
        let state = match self.state {
            JobState::Waiting => "waiting",
            JobState::Running => "running",
            JobState::Failed => "failed",
            JobState::Done => "done",
        };
        format!(
            r#"{{"id":{},"kind":"{}","head":"{}","file":"{}","done":{},"total":{},"bytes":{bytes},"totalBytes":{},"itemBytes":0,"rate":{rate},"left":{left},"state":"{state}","reason":"{}","output":[],"undo":{},"cancelled":{},"phase":"","check":"","receipt":"","note":"","target":"{}","at":{},"label":""}}"#,
            self.id,
            if self.moving { "move" } else { "copy" },
            escape(&self.head()),
            escape(&self.file),
            self.done,
            self.total,
            self.total_bytes,
            escape(&self.reason),
            self.undo,
            self.cancelled,
            escape(&self.target),
            if self.state == JobState::Done {
                self.done
            } else {
                (self.done + 1).min(self.total)
            },
        )
    }
}

#[derive(Default)]
pub struct Jobs {
    list: Mutex<(Vec<Job>, Option<Instant>)>,
    settled: Condvar,
}

impl Jobs {
    fn list(&self) -> std::sync::MutexGuard<'_, (Vec<Job>, Option<Instant>)> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, job: Job) {
        let mut list = self.list();
        list.0.push(job);
        if list.0.len() > MAX_KEPT
            && let Some(at) = list.0.iter().position(|job| !job.unfinished())
        {
            list.0.remove(at);
        }
    }

    /// Changes one job and reports it.
    pub fn update(&self, out: &Out, id: u64, change: impl FnOnce(&mut Job)) {
        let mut list = self.list();
        let Some(job) = list.0.iter_mut().find(|job| job.id == id) else {
            return;
        };
        change(job);
        let json = job.json();
        let unfinished = list.0.iter().filter(|job| job.unfinished()).count();
        list.1 = Some(Instant::now());
        drop(list);
        self.settled.notify_all();
        out.line(format!(
            r#"{{"t":"job","job":{json},"unfinished":{unfinished}}}"#
        ));
    }

    /// A progress line, at most one per `PACE`; copying threads that find the list busy just go on.
    pub fn progress(&self, out: &Out, id: u64, file: &str) {
        let due = match self.list.try_lock() {
            Ok(list) => list.1.is_none_or(|at| at.elapsed() >= PACE),
            Err(_) => false,
        };
        if due {
            self.update(out, id, |job| job.file = file.to_string());
        }
    }

    pub fn cancel(&self, id: u64) {
        if let Some(job) = self.list().0.iter().find(|job| job.id == id) {
            job.meter.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn dismiss(&self, id: u64) {
        self.list().0.retain(|job| job.id != id || job.unfinished());
    }

    pub fn report(&self, out: &Out) {
        let list = self.list();
        let rows: Vec<String> = list.0.iter().rev().map(Job::json).collect();
        let unfinished = list.0.iter().filter(|job| job.unfinished()).count();
        drop(list);
        out.line(format!(
            r#"{{"t":"jobs","jobs":[{}],"unfinished":{unfinished},"newest":null,"head":""}}"#,
            rows.join(",")
        ));
    }

    /// Whether every job settled within `bound`.
    pub fn idle_within(&self, bound: Duration) -> bool {
        let list = self.list();
        let (list, _) = self
            .settled
            .wait_timeout_while(list, bound, |list| list.0.iter().any(Job::unfinished))
            .unwrap_or_else(PoisonError::into_inner);
        !list.0.iter().any(Job::unfinished)
    }
}
