//! The DEVICES group's service: lsblk polled into rail rows, and the gio mount and unmount legs.
use super::listing::MAX_RETRIES;
use super::process::{Job, Outcome, MISSING};
use flea::ui_logic_device_rail::devices::{host_label, parse_devices, LSBLK_ARGV};
use flea::ui_logic_device_rail::mounts::same_entries;
use flea::ui_logic_device_rail::power::{mount_detail, Queued};
use flea::ui_logic_device_rail::{Kind, Note, RailEntry};

#[path = "devices_mount.rs"]
mod mount;

/// A child the service runs; one of each at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proc {
    List,
    Mount,
    Unmount,
    Eject,
    Lock,
}

/// What the service asks of its driver and the window.
#[derive(Debug)]
pub enum Effect {
    Start(Proc, Job),
    Kill(Proc),
    /// Kills a hung child and frees its slot at once; its late exit answers nothing.
    Retire(Proc),
    Opened(String),
    Message(Note, bool),
    /// A known limit, not a failure: the footer says it with the dismiss key after it.
    Explain(Note),
    Operation {
        headline: Option<Note>,
        detail: String,
    },
    Quiesce(String),
    UnlockRequested {
        device: String,
        label: String,
        size: u64,
        fstype: String,
    },
    Forget(Note),
    ReadSectors(String),
    /// A release ended with its volume still mounted, so the panes it moved go back.
    Restore(Vec<Moved>),
    /// A phone's Unmount waits until the window has checked its transfers against the phone.
    ReleasePhone {
        key: String,
        uri: String,
        label: String,
    },
}

/// A pane a release moved off its volume: its side, the folder it left and the place it landed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub side: usize,
    pub from: String,
    pub to: String,
}

pub const POLL_MS: u64 = 5_000;
pub const LIST_TIMEOUT_MS: u64 = 10_000;
pub const MOUNT_TIMEOUT_MS: u64 = 15_000;
pub const EJECT_VERDICT_MS: u64 = 15_000;
pub const POWER_OFF_WAIT_MS: u64 = 15_000;

#[derive(Debug, Default)]
pub struct Devices {
    pub entries: Vec<RailEntry>,
    pub revision: u64,
    pub show_unmounted: bool,
    pub polling: bool,
    /// When true, idle background discovery wakes from kernel events instead of a 5 s timer.
    pub event_driven: bool,
    pub hostname: String,
    pub first_answered: bool,
    pub list_timed_out: bool,
    pub listing: String,
    pub(super) running: [bool; 5],
    pub(super) listings_started: u64,
    pub(super) verdict_from: u64,
    stream_pending: bool,
    poll_again: bool,
    poll_armed: bool,
    next_poll: u64,
    retry_at: Option<u64>,
    retries: u32,
    // lsblk kept failing past its retries: parked like a missing one until something asks again.
    pub(super) parked: bool,
    // lsblk is not installed: only a device event or a window's return lists again.
    pub(super) missing: bool,
    list_deadline: Option<u64>,
    mount_deadline: Option<u64>,
    pub(super) verdict_deadline: Option<u64>,
    pub(super) power_deadline: Option<u64>,
    pending_open_device: String,
    pending_open_label: String,
    pub(super) unmount_label: String,
    pub(super) unmount_device: String,
    pub(super) unmounting: bool,
    pub(super) eject_device: String,
    pub(super) eject_drives: Vec<String>,
    pub(super) eject_label: String,
    pub(super) eject_loop: bool,
    pub(super) detach_failed: bool,
    pub(super) power_disk: String,
    pub(super) power_queue: Vec<Queued>,
    pub(super) power_sectors: String,
    pub(super) power_leg: String,
    /// The volume the release in flight moved panes off, and those panes.
    pub(super) moved: (String, Vec<Moved>),
    pub(super) unmount_ended_late: bool,
    pub(super) eject_ended_late: bool,
    pub(super) last_verdict: Option<Note>,
    pub(super) lock_label: String,
    pub(super) lock_backing: String,
    pub(super) lock_queue: Vec<(String, String)>,
    pub(super) lock_checks: Vec<(String, String, u64)>,
    pub(super) children: super::release_deadline::ChildDeadlines,
}

impl Devices {
    pub fn new(hostname: &str) -> Self {
        Self {
            show_unmounted: true,
            polling: true,
            hostname: hostname.to_string(),
            ..Self::default()
        }
    }

    pub fn running(&self, proc: Proc) -> bool {
        self.running[proc as usize]
    }

    pub(super) fn start(&mut self, proc: Proc, job: Job) -> Effect {
        self.running[proc as usize] = true;
        Effect::Start(proc, job)
    }

    /// A release in flight: an eject awaiting its verdict, a power-off chain, or a user unmount.
    pub fn releasing(&self) -> bool {
        !self.eject_device.is_empty() || self.unmounting
    }

    fn active_operation(&self) -> bool {
        self.releasing()
            || !self.pending_open_device.is_empty()
            || !self.power_disk.is_empty()
            || !self.lock_checks.is_empty()
    }

    fn poll_wanted(&self) -> bool {
        if self.missing || self.parked {
            return self.active_operation();
        }
        if self.event_driven {
            !self.first_answered || self.active_operation()
        } else {
            self.polling || !self.first_answered || self.active_operation()
        }
    }

    pub(super) fn set_polling(&mut self, active: bool) {
        self.polling = active;
        if !active {
            self.retry_at = None;
            self.retries = 0;
            self.parked = false;
        }
    }

    /// The launch listed the drives itself, so the first poll is due an interval later, as if it had run now.
    pub(super) fn answered_at_launch(&mut self) {
        self.poll_armed = true;
        self.next_poll = POLL_MS;
    }

    /// An ask from outside the retry timer: a device event, a window's return or an operation starts a fresh count.
    pub fn poll(&mut self, now: u64) -> Vec<Effect> {
        if self.running(Proc::List) || self.stream_pending {
            self.poll_again = true;
            return Vec::new();
        }
        self.retries = 0;
        self.parked = false;
        self.list(now)
    }

    fn list(&mut self, now: u64) -> Vec<Effect> {
        self.retry_at = None;
        self.poll_again = false;
        self.list_timed_out = false;
        self.stream_pending = true;
        self.listings_started += 1;
        self.next_poll = now + POLL_MS;
        self.list_deadline = Some(now + LIST_TIMEOUT_MS);
        let mut out = vec![self.start(Proc::List, Job::plain(LSBLK_ARGV))];
        out.extend(self.flush_stat().map(Effect::ReadSectors));
        out
    }

    /// A user operation returning from idle starts a new periodic polling interval.
    pub(super) fn resume_operation_polling(&mut self, now: u64) {
        if self.event_driven && self.active_operation() && self.next_poll <= now {
            self.next_poll = now + POLL_MS;
        }
    }

    /// Run one refresh after the previous answer has been handed to its callers.
    pub(super) fn poll_after_exit(&mut self, now: u64, failed: bool) -> Vec<Effect> {
        self.retry_at = None;
        if !failed || self.missing {
            self.retries = 0;
            self.parked = false;
        } else if self.retries < MAX_RETRIES {
            self.retries += 1;
            self.retry_at = self.polling.then_some(now + POLL_MS);
        } else {
            self.parked = true;
        }
        if self.poll_again {
            self.poll(now)
        } else {
            Vec::new()
        }
    }

    /// The earliest moment tick has work, so a driver arms one timer instead of polling frames.
    pub fn deadline(&self) -> Option<u64> {
        let poll = (self.poll_wanted() && self.poll_armed && !self.stream_pending)
            .then_some(self.next_poll);
        let retry = self.retry_at.filter(|_| !self.stream_pending);
        [
            poll,
            retry,
            self.list_deadline,
            self.mount_deadline,
            self.verdict_deadline,
            self.power_deadline,
            self.children.earliest(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Every timer the service keeps, as deadlines against one clock.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        let wanted = self.poll_wanted();
        let initial = self.event_driven && self.polling && !self.poll_armed;
        let retry = self.retry_at.is_some_and(|at| now >= at);
        if !self.stream_pending
            && (initial || retry || (wanted && (!self.poll_armed || now >= self.next_poll)))
        {
            out.extend(self.list(now));
        }
        self.poll_armed = wanted || (self.event_driven && self.polling);
        if self.list_deadline.is_some_and(|at| now >= at) {
            self.list_deadline = None;
            if self.running(Proc::List) {
                self.list_timed_out = true;
                out.push(Effect::Kill(Proc::List));
            }
        }
        if self.mount_deadline.is_some_and(|at| now >= at) {
            self.mount_deadline = None;
            if !self.pending_open_device.is_empty() {
                self.pending_open_device.clear();
                out.push(Effect::Message(
                    Note::new("device.no_folder", &[&self.pending_open_label]),
                    true,
                ));
            }
        }
        if self.verdict_deadline.is_some_and(|at| now >= at) {
            self.verdict_deadline = None;
            out.extend(self.report_eject(
                flea::ui_logic_device_rail::eject::Verdict::Unknown,
                &[],
                "",
            ));
        }
        if self.power_deadline.is_some_and(|at| now >= at) {
            self.power_deadline = None;
            out.extend(self.power_off_expired());
        }
        out.extend(self.children_expired(now));
        out
    }

    pub fn list_exited(&mut self, outcome: &Outcome) -> Vec<Effect> {
        self.running[Proc::List as usize] = false;
        self.list_deadline = None;
        self.stream_pending = false;
        self.missing = outcome.code == MISSING;
        let witness =
            (!self.list_timed_out && outcome.code == 0).then_some(outcome.stdout.as_str());
        let mut out = self.judge_locks(witness);
        if !self.list_timed_out {
            out.extend(self.judge_eject(&outcome.stdout));
            self.listing = outcome.stdout.clone();
            out.extend(self.rebuild());
        }
        self.first_answered = true;
        out
    }

    /// The launch's listing, taken while this source's own first one still runs: its slot and deadline stay its own.
    pub(super) fn answer_early(&mut self, listing: String) -> Vec<Effect> {
        self.listing = listing;
        self.first_answered = true;
        self.rebuild()
    }

    pub fn rebuild(&mut self) -> Vec<Effect> {
        let rows: Vec<RailEntry> = parse_devices(&self.listing, self.show_unmounted)
            .into_iter()
            .map(|mut r| {
                if r.kind == Kind::Disk {
                    r.label = host_label(&r.label, &self.hostname);
                }
                r.uuid.clear();
                r
            })
            .collect();
        if !same_entries(&self.entries, &rows) {
            self.entries = rows;
            self.revision += 1;
        }
        self.open_when_mounted()
    }

    pub(crate) fn awaiting_mount(&self) -> bool {
        !self.pending_open_device.is_empty()
    }

    fn open_when_mounted(&mut self) -> Vec<Effect> {
        if self.pending_open_device.is_empty() {
            return Vec::new();
        }
        let Some(e) = self
            .entries
            .iter()
            .find(|e| e.device == self.pending_open_device && e.mounted)
        else {
            return Vec::new();
        };
        let path = e.path.clone();
        self.pending_open_device.clear();
        self.mount_deadline = None;
        vec![Effect::Opened(path)]
    }
}

/// A failed operation: its sentence and gio's own reason as the detail line.
pub(super) fn failure(headline: Option<Note>, stderr: &str) -> Effect {
    Effect::Operation {
        headline,
        detail: mount_detail(stderr),
    }
}
