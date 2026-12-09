use super::super::devices::LIST_TIMEOUT_MS;
use super::{Card, Effect, Job, Outcome, Proc, Stage};
use flea::ui_logic_device_rail::{
    unlock::{parse_mounted, unlocked_note},
    Note,
};

#[derive(Debug)]
pub(super) enum MountAttempt {
    Default(String),
    Detect(String),
    ReadOnly,
}

impl Card {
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

    pub(super) fn mount_exited(&mut self, outcome: &Outcome, now: u64) -> Vec<Effect> {
        let attempt = self.mount_attempt.take();
        if self.stage == Stage::Abandon {
            let (device, label) = (self.abandon_device.clone(), self.abandon_label.clone());
            return vec![self.lock_container(false, &device, &label)];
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
                    vec![self.mount_job(MountAttempt::ReadOnly, argv.into())]
                } else {
                    vec![self.lock_container(true, "", "")]
                }
            }
            Some(attempt) => self.finish_mount(outcome, matches!(attempt, MountAttempt::ReadOnly)),
            None => Vec::new(),
        }
    }

    fn finish_mount(&mut self, outcome: &Outcome, read_only: bool) -> Vec<Effect> {
        let folder = if outcome.code == 0 {
            parse_mounted(&outcome.stdout)
        } else {
            String::new()
        };
        if folder.is_empty() {
            return vec![self.lock_container(true, "", "")];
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
