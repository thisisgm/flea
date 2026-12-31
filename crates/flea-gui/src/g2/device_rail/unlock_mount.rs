use super::super::devices::LIST_TIMEOUT_MS;
use super::{Card, Effect, Job, Outcome, Proc, Stage};
use flea::ui_logic_device_rail::{
    unlock::{parse_mounted, unlocked_note},
    Note,
};

/// A mount may replay a journal or wait on a password prompt; the way back out does neither for long.
pub const MOUNT_LEG_MS: u64 = 60_000;
pub const RELEASE_LEG_MS: u64 = 30_000;

#[derive(Debug)]
pub(super) enum MountAttempt {
    Default(String),
    Detect(String),
    ReadOnly(String),
    /// Unmounts what an abandoned or hung mount may have left, since udisks refuses to lock a mounted container.
    Release,
}

impl Card {
    pub(crate) fn rolling_back_mount(&self) -> bool {
        matches!(self.mount_attempt, Some(MountAttempt::Release))
    }

    pub(super) fn start_mount(&mut self, mapped: String) -> Effect {
        self.stage = Stage::Mount;
        let argv = ["udisksctl", "mount", "--block-device", &mapped].map(str::to_owned);
        self.mount_job(MountAttempt::Default(mapped), argv.into())
    }

    fn mount_job(&mut self, attempt: MountAttempt, argv: Vec<String>) -> Effect {
        self.mount_attempt = Some(attempt);
        self.running[Proc::Mount as usize] = true;
        Effect::Start(Proc::Mount, Job::c_locale(argv))
    }

    /// Times the child an exit has just started; the filesystem probe keeps the card's own bound.
    pub(super) fn arm_leg(&mut self, now: u64) {
        if self.leg_due.is_some() {
            return;
        }
        let wait = match self.mount_attempt {
            _ if self.running(Proc::Lock) => RELEASE_LEG_MS,
            _ if !self.running(Proc::Mount) => return,
            Some(MountAttempt::Detect(_)) => return,
            Some(MountAttempt::Release) => RELEASE_LEG_MS,
            _ => MOUNT_LEG_MS,
        };
        self.leg_due = Some(now + wait);
    }

    /// Ends a hung child; its exit then settles the card as a refusal of the same step would.
    pub(super) fn leg_expired(&mut self, now: u64) -> Vec<Effect> {
        if self.leg_due.is_none_or(|at| now < at) {
            return Vec::new();
        }
        self.leg_due = None;
        [Proc::Mount, Proc::Lock]
            .into_iter()
            .filter(|proc| self.running(*proc))
            .map(Effect::Kill)
            .collect()
    }

    /// Only a mount that udisks refused is known to have left nothing mounted.
    fn release_or_lock(&mut self, attempt: Option<MountAttempt>, outcome: &Outcome) -> Effect {
        match attempt {
            Some(MountAttempt::Default(mapped) | MountAttempt::ReadOnly(mapped))
                if outcome.code <= 0 =>
            {
                let argv = ["udisksctl", "unmount", "--block-device", &mapped].map(str::to_owned);
                self.mount_job(MountAttempt::Release, argv.into())
            }
            _ if self.stage == Stage::Abandon => {
                let (device, label) = (self.abandon_device.clone(), self.abandon_label.clone());
                self.lock_container(false, &device, &label)
            }
            _ => self.lock_container(true, "", ""),
        }
    }

    pub(super) fn mount_exited(&mut self, outcome: &Outcome, now: u64) -> Vec<Effect> {
        let attempt = self.mount_attempt.take();
        if self.stage == Stage::Abandon {
            return vec![self.release_or_lock(attempt, outcome)];
        }
        if self.stage != Stage::Mount {
            return Vec::new();
        }
        match attempt {
            // ntfs3 refuses dirty or irregular NTFS volumes; probe FSTYPE so only NTFS gets one read-only retry.
            Some(MountAttempt::Default(mapped)) if outcome.code > 0 => {
                self.deadline = Some(now + LIST_TIMEOUT_MS);
                let argv = [
                    "lsblk",
                    "--nodeps",
                    "--noheadings",
                    "--output",
                    "FSTYPE",
                    "--",
                    &mapped,
                ]
                .map(str::to_owned);
                vec![self.mount_job(MountAttempt::Detect(mapped), argv.into())]
            }
            Some(MountAttempt::Detect(mapped)) => {
                let in_time = self.deadline.take().is_some_and(|at| now < at);
                // Sample lsblk -no FSTYPE stdout: "ntfs\n" (empty or another type skips retry).
                if in_time
                    && outcome.code == 0
                    && outcome.stdout.trim().eq_ignore_ascii_case("ntfs")
                {
                    let argv = [
                        "udisksctl",
                        "mount",
                        "--block-device",
                        &mapped,
                        "--filesystem-type",
                        "ntfs",
                        "--options",
                        "ro",
                    ]
                    .map(str::to_owned);
                    vec![self.mount_job(MountAttempt::ReadOnly(mapped), argv.into())]
                } else {
                    vec![self.lock_container(true, "", "")]
                }
            }
            Some(attempt) => self.finish_mount(outcome, attempt),
            None => Vec::new(),
        }
    }

    fn finish_mount(&mut self, outcome: &Outcome, attempt: MountAttempt) -> Vec<Effect> {
        let read_only = matches!(attempt, MountAttempt::ReadOnly(_));
        let folder = if outcome.code == 0 && !matches!(attempt, MountAttempt::Release) {
            parse_mounted(&outcome.stdout)
        } else {
            String::new()
        };
        if folder.is_empty() {
            return vec![self.release_or_lock(Some(attempt), outcome)];
        }
        let label = self.label.clone();
        let note = if read_only {
            Note::new("feedback.os.read_only", &[])
        } else {
            unlocked_note(&label)
        };
        self.stage = Stage::Idle;
        self.field.clear();
        self.opened = false;
        vec![
            Effect::Closed,
            Effect::Unlocked {
                path: folder,
                label,
                note,
            },
        ]
    }
}
