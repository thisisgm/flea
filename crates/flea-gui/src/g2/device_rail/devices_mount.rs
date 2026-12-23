//! Mount and unmount completion for the device list.
use super::{failure, Devices, Effect, Job, Note, Outcome, Proc, MOUNT_TIMEOUT_MS};
use flea::ui_logic_device_rail::devices::mount_timer_start;
use flea::ui_logic_device_rail::encrypted::cannot_unlock;
use flea::ui_logic_device_rail::power::{mount_error, Op};

impl Devices {
    /// A disk or mounted volume opens; a locked one asks for its passphrase; any other mounts first.
    pub fn activate(&mut self, index: usize) -> Vec<Effect> {
        let Some(e) = self.entries.get(index).cloned() else {
            return Vec::new();
        };
        if let Some(note) = self.release_note(&e.device) {
            return vec![Effect::Message(note, false)];
        }
        if e.locked && cannot_unlock(&e.fstype) {
            return vec![Effect::Explain(Note::new(
                "device.unlock.filevault",
                &[&e.label],
            ))];
        }
        if e.locked {
            let request = Effect::UnlockRequested {
                device: e.device,
                label: e.label,
                size: e.size.unwrap_or(0),
                fstype: e.fstype,
            };
            return vec![request];
        }
        if e.mounted {
            return vec![Effect::Opened(e.path)];
        }
        if self.running(Proc::Mount) {
            return vec![Effect::Message(
                Note::new("device.another_mounting", &[]),
                false,
            )];
        }
        self.pending_open_device = e.device.clone();
        self.pending_open_label = e.label.clone();
        vec![self.start(Proc::Mount, Job::plain(&["gio", "mount", "-d", &e.device]))]
    }

    pub fn mount_exited(&mut self, outcome: &Outcome, now: u64) -> Vec<Effect> {
        self.running[Proc::Mount as usize] = false;
        self.children.clear(Proc::Mount);
        let label = self.pending_open_label.clone();
        let sentence = mount_error(Op::Mount, outcome.code, &outcome.stderr, &label);
        if mount_timer_start(outcome.code) || (sentence.is_none() && !label.is_empty()) {
            self.mount_deadline = Some(now + MOUNT_TIMEOUT_MS);
            return self.poll(now);
        }
        self.mount_deadline = None;
        self.pending_open_device.clear();
        let headline = sentence.unwrap_or_else(|| Note::new("device.mount_failed", &[&label]));
        vec![failure(Some(headline), &outcome.stderr)]
    }

    /// gio never answered: the row's own wait ends with it, and a mount that lands later only lists.
    pub(in crate::g2::device_rail) fn mount_abandoned(&mut self) -> Vec<Effect> {
        self.running[Proc::Mount as usize] = false;
        self.mount_deadline = None;
        self.pending_open_device.clear();
        let note = Note::new("device.mount_failed", &[&self.pending_open_label]);
        vec![failure(Some(note), "")]
    }

    pub fn unmount_exited(&mut self, outcome: &Outcome, now: u64) -> Vec<Effect> {
        self.running[Proc::Unmount as usize] = false;
        self.children.clear(Proc::Unmount);
        self.unmounting = false;
        if std::mem::take(&mut self.unmount_ended_late) {
            return self.poll(now);
        }
        let mut out = Vec::new();
        if !self.power_disk.is_empty() {
            if outcome.code != 0 {
                let mounted = self.volume_pending(true);
                self.end_chain();
                let headline = mount_error(
                    Op::Unmount,
                    outcome.code,
                    &outcome.stderr,
                    &self.eject_label,
                );
                out.extend(self.chain_failure(headline, &outcome.stderr));
                out.extend(self.put_back(mounted));
            } else {
                out.extend(self.power_off_next(now));
            }
            out.extend(self.poll(now));
            return out;
        }
        if outcome.code != 0 {
            out.push(failure(
                mount_error(
                    Op::Unmount,
                    outcome.code,
                    &outcome.stderr,
                    &self.unmount_label,
                ),
                &outcome.stderr,
            ));
            out.extend(self.put_back(true));
        } else {
            self.moved.1.clear();
            let (device, label, listing) = (
                self.unmount_device.clone(),
                self.unmount_label.clone(),
                self.listing.clone(),
            );
            if let Some(lock) = self.lock_crypt(&device, &label, &listing) {
                out.extend(lock);
                return out;
            }
        }
        out.extend(self.poll(now));
        out
    }
}
