//! The confirmation a running or queued job asks before Cancel stops it; Keep running is focused first.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelJobButton {
    Keep,
    Stop,
}

pub const CANCEL_JOB_BUTTONS: [CancelJobButton; 2] = [CancelJobButton::Keep, CancelJobButton::Stop];

impl CancelJobButton {
    pub fn label_key(self) -> &'static str {
        match self {
            CancelJobButton::Keep => "jobs.cancel_confirm.keep",
            CancelJobButton::Stop => "jobs.cancel_confirm.stop",
        }
    }
}

impl Operations {
    pub(super) fn cancel_job_key(&mut self, focus: CancelJobButton, key: Key) {
        match key {
            Key::Escape => self.dialog = None,
            Key::Activate => self.press_cancel_job(focus),
            _ => {
                if let Some(Dialog::CancelJob { focus: f, .. }) = &mut self.dialog {
                    *f = collide::walk(&CANCEL_JOB_BUTTONS, focus, key, CancelJobButton::Keep);
                }
            }
        }
    }

    fn job_unfinished(&self, id: u64) -> bool {
        (self.wire.transfer.running && self.wire.transfer.id == id)
            || self
                .jobs
                .rows
                .iter()
                .any(|row| row.id == id && jobs::unfinished(row))
    }

    pub(super) fn ask_cancel_job(&mut self, id: u64) {
        if self.dialog.is_some() || !self.job_unfinished(id) {
            return;
        }
        let headline = self
            .blocks
            .iter()
            .find(|(_, block)| block.id == id)
            .map(|(_, block)| block.head.clone())
            .unwrap_or_default();
        self.dialog = Some(Dialog::CancelJob {
            id,
            headline,
            focus: CancelJobButton::Keep,
        });
    }

    pub(super) fn press_cancel_job(&mut self, button: CancelJobButton) {
        let Some(Dialog::CancelJob { id, .. }) = self.dialog else {
            return;
        };
        self.dialog = None;
        if button == CancelJobButton::Stop {
            self.job_action(id, jobs::Action::Cancel);
        }
    }

    /// Closes the question once its job ends; true when it closed.
    pub(super) fn prune_cancel_job(&mut self) -> bool {
        let ended =
            matches!(self.dialog, Some(Dialog::CancelJob { id, .. }) if !self.job_unfinished(id));
        if ended {
            self.dialog = None;
            self.changed = true;
        }
        ended
    }
}
