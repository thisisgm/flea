//! Bounds every gio and udisks child the service starts, so a hung drive never holds the rail.
use super::devices::{failure, Devices, Effect, Proc};
use super::process::Outcome;
use flea::ui_logic_device_rail::eject::Verdict;
use flea::ui_logic_device_rail::unlock::backing_for;
use flea::ui_logic_device_rail::Note;

/// An unmount, eject or lock may wait on a password prompt, so it gets longer than a power-off leg.
pub const RELEASE_WAIT_MS: u64 = 30_000;
/// A mount may replay a journal or wait on a password prompt.
pub const MOUNT_CHILD_WAIT_MS: u64 = 120_000;

/// When each running child is given up; a power-off chain keeps its own deadline.
#[derive(Debug, Default)]
pub(super) struct ChildDeadlines {
    release: Option<u64>,
    lock: Option<u64>,
    mount: Option<u64>,
}

impl ChildDeadlines {
    pub(super) fn earliest(&self) -> Option<u64> {
        [self.release, self.lock, self.mount]
            .into_iter()
            .flatten()
            .min()
    }

    pub(super) fn clear(&mut self, proc: Proc) {
        match proc {
            Proc::Unmount | Proc::Eject => self.release = None,
            Proc::Lock => self.lock = None,
            Proc::Mount => self.mount = None,
            Proc::List => {}
        }
    }
}

fn take_due(deadline: &mut Option<u64>, now: u64) -> bool {
    let due = deadline.is_some_and(|at| now >= at);
    if due {
        *deadline = None;
    }
    due
}

impl Devices {
    /// The driver has started `proc`; a release held by its quiesce is timed only from here.
    pub fn child_started(&mut self, proc: Proc, now: u64) {
        match proc {
            Proc::Unmount | Proc::Eject if self.power_disk.is_empty() => {
                self.power_sectors.clear();
                self.children.release = Some(now + RELEASE_WAIT_MS);
            }
            Proc::Lock => self.children.lock = Some(now + RELEASE_WAIT_MS),
            Proc::Mount => self.children.mount = Some(now + MOUNT_CHILD_WAIT_MS),
            Proc::Unmount | Proc::Eject | Proc::List => {}
        }
    }

    /// The stat file whose write counter shows a release still flushing: its drive for an eject, its partition for an unmount.
    pub(super) fn flush_stat(&self) -> Option<String> {
        let device = if !self.power_disk.is_empty() {
            self.power_disk.clone()
        } else if self.children.release.is_none() {
            return None;
        } else if self.unmounting {
            let backing = backing_for(&self.listing, &self.unmount_device);
            if backing.is_empty() {
                self.unmount_device.clone()
            } else {
                backing
            }
        } else {
            self.eject_drives.first()?.clone()
        };
        let name = flea::ui_logic_device_rail::power::sys_base(&device);
        (!name.is_empty() && !name.contains('/')).then(|| format!("/sys/class/block/{name}/stat"))
    }

    /// Data still reaching the drive is progress, so the running release gets its whole wait again.
    pub(super) fn release_progressed(&mut self, now: u64) {
        if self.children.release.is_some() {
            self.children.release = Some(now + RELEASE_WAIT_MS);
        }
    }

    /// Gives up each child past its deadline and frees its slot, so the next request can run.
    pub(super) fn children_expired(&mut self, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        if take_due(&mut self.children.release, now) {
            if self.running(Proc::Unmount) {
                out.extend(self.unmount_expired(now));
            } else if self.running(Proc::Eject) {
                self.running[Proc::Eject as usize] = false;
                out.push(Effect::Retire(Proc::Eject));
                // The kernel may still be flushing, so a hung eject is never called safe.
                out.extend(self.report_eject(Verdict::Unknown, &[], ""));
                out.extend(self.poll(now));
            }
        }
        if take_due(&mut self.children.lock, now) && self.running(Proc::Lock) {
            out.push(Effect::Retire(Proc::Lock));
            out.extend(self.lock_exited(&Outcome::code(-1), now));
        }
        if take_due(&mut self.children.mount, now) && self.running(Proc::Mount) {
            out.push(Effect::Retire(Proc::Mount));
            out.extend(self.mount_abandoned());
            out.extend(self.poll(now));
        }
        out
    }

    fn unmount_expired(&mut self, now: u64) -> Vec<Effect> {
        self.running[Proc::Unmount as usize] = false;
        self.unmounting = false;
        // Its volume may still hang or may yet go, so the moved panes stay where they are.
        self.moved.1.clear();
        let note = Note::new("device.unmount_failed", &[&self.unmount_label]);
        let mut out = vec![Effect::Retire(Proc::Unmount), failure(Some(note), "")];
        out.extend(self.poll(now));
        out
    }
}
