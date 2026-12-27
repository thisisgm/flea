//! Job actions and collision state on the existing operations owner.
use super::*;

#[derive(Clone)]
pub(crate) struct Receipt {
    text: String,
    primary: String,
}

impl Receipt {
    fn new(catalog: &I18n, preset: &str, text: &str) -> Self {
        let hint = flea::ui_logic_file_ops::undo_hint(catalog, preset);
        Self {
            text: text.into(),
            primary: text
                .strip_suffix(&hint)
                .filter(|_| !hint.is_empty())
                .unwrap_or(text)
                .into(),
        }
    }

    pub(crate) fn owns(&self, notice: &str) -> bool {
        notice.is_empty() || notice == self.text || notice == self.primary
    }

    pub(crate) fn revoke_undo(
        &self,
        messages: &mut flea::ui_logic_status_feedback::messages::Messages,
    ) {
        messages.revoke_notice_undo(&self.text, &self.primary);
    }
}

impl Operations {
    fn job_can_cancel(&self, row: &flea::ui_logic_file_ops::JobRow) -> bool {
        jobs::unfinished(row)
            && row.state != "cancelling"
            && !self.writing_jobs.contains(&row.id)
            && self
                .pending_transfer_job
                .as_ref()
                .is_none_or(|pending| pending.id != row.id)
    }

    pub(crate) fn cancellable_job(&self, id: u64) -> Option<&flea::ui_logic_file_ops::JobRow> {
        self.job_row(id).filter(|row| self.job_can_cancel(row))
    }

    fn job_row(&self, id: u64) -> Option<&flea::ui_logic_file_ops::JobRow> {
        self.job_positions
            .get(&id)
            .and_then(|&at| self.jobs.rows.get(at))
            .filter(|row| {
                #[cfg(test)]
                super::super::atomic_tests::jobs_cancel_r3_tests::count_eligibility_probe();
                row.id == id
            })
    }

    // The ordered rows change position only when a new row enters or a snapshot replaces them.
    fn index_job_rows(&mut self) {
        self.job_positions.clear();
        self.job_positions.extend(
            self.jobs
                .rows
                .iter()
                .enumerate()
                .map(|(at, row)| (row.id, at)),
        );
    }

    fn update_job_row(&mut self, row: flea::ui_logic_file_ops::JobRow) -> bool {
        let len = self.jobs.rows.len();
        let changed = self.jobs.update(row);
        if self.jobs.rows.len() != len {
            self.index_job_rows();
        }
        changed
    }

    pub(super) fn refresh_job_row(&mut self, catalog: &I18n, job: flea::ui_logic_file_ops::JobRow) {
        self.changed = false;
        let job = self.transfer_job(catalog, job);
        self.changed |= self.update_job_row(job);
    }

    pub(super) fn transfer_started(
        &mut self,
        catalog: &I18n,
        id: u64,
        n: u64,
        moving: bool,
        extract: bool,
    ) {
        self.writing_jobs.remove(&id);
        if self.wire.started(id, moving, n, extract) {
            self.release_transfer_job();
            self.transfer_cancelling = false;
            self.transfer_receipt = None;
            self.sticky = lines::progress_line(catalog, &self.wire.transfer);
        }
    }

    pub(in crate::g2::file_ops) fn oldest_cancellable_running_job(&self) -> Option<u64> {
        self.jobs
            .rows
            .iter()
            .rev()
            .find(|row| jobs::state(row) == jobs::State::Running && self.job_can_cancel(row))
            .map(|row| row.id)
    }

    pub(super) fn ask_stop_job(&mut self, catalog: &I18n, id: u64) {
        if !self.open()
            && let Some(row) = self.cancellable_job(id)
        {
            self.dialog = Some(Dialog::StopJob {
                id,
                head: jobs::head_line(catalog, row),
                focus: StopButton::KeepRunning,
            });
        }
    }

    pub(super) fn stop_job_key(&mut self, id: u64, focus: StopButton, key: Key) {
        match key {
            Key::Escape => self.answer_stop_job(id, StopButton::KeepRunning),
            Key::Activate => self.answer_stop_job(id, focus),
            _ => {
                if let Some(Dialog::StopJob { focus: current, .. }) = &mut self.dialog {
                    *current = collide::walk(&StopButton::ALL, focus, key, StopButton::KeepRunning);
                }
            }
        }
    }

    pub(super) fn answer_stop_job(&mut self, id: u64, button: StopButton) {
        if self.close_stop_job(id) && button == StopButton::Stop {
            self.job_action(id, jobs::Action::Cancel);
        }
    }

    pub(super) fn sync_stop_job(&mut self, catalog: &I18n, refresh_head: bool) {
        let Some(Dialog::StopJob { id, .. }) = self.dialog else {
            return;
        };
        let Some(row) = self.cancellable_job(id) else {
            self.close_stop_job(id);
            return;
        };
        if refresh_head {
            let updated = jobs::head_line(catalog, row);
            if let Some(Dialog::StopJob { head, .. }) = &mut self.dialog
                && *head != updated
            {
                *head = updated;
                self.changed = true;
            }
        }
    }

    fn close_stop_job(&mut self, id: u64) -> bool {
        if matches!(self.dialog, Some(Dialog::StopJob { id: target, .. }) if target == id) {
            self.dialog = None;
            self.changed = true;
            return true;
        }
        false
    }

    pub fn job_action(&mut self, id: u64, action: jobs::Action) {
        if action == jobs::Action::Cancel {
            if self.cancellable_job(id).is_none() {
                return;
            }
            if self.wire.transfer.running && self.wire.transfer.id == id {
                self.cancel_transfer();
                return;
            }
        }
        if action == jobs::Action::Retry
            && self
                .job_row(id)
                .is_none_or(|row| jobs::state(row) != jobs::State::Failed)
        {
            return;
        }
        self.outbox.push(jobs::request(action.op(), id));
    }

    pub fn cancel_emptying(&mut self) {
        if self.emptying.running {
            self.outbox.push(format!(
                "{{\"c\":\"transfercancel\",\"id\":{}}}",
                self.emptying.id
            ));
        }
    }

    pub fn cancel_transfer(&mut self) {
        if self.wire.transfer.cancel_enabled() && !self.transfer_cancelling {
            self.transfer_cancelling = true;
            if let Some(job) = self
                .jobs
                .rows
                .iter_mut()
                .find(|job| job.id == self.wire.transfer.id)
            {
                job.state = "cancelling".into();
            }
            self.outbox.push(format!(
                "{{\"c\":\"transfercancel\",\"id\":{}}}",
                self.wire.transfer.id
            ));
        }
    }

    // Jobs can finish before the transfer reply reaches this owner; only that reply ends its presentation.
    fn transfer_job(
        &mut self,
        catalog: &I18n,
        mut job: flea::ui_logic_file_ops::JobRow,
    ) -> flea::ui_logic_file_ops::JobRow {
        let terminal = !jobs::unfinished(&job);
        if terminal {
            self.changed |= self.writing_jobs.remove(&job.id);
        }
        let transfer = &self.wire.transfer;
        if !transfer.running || transfer.id != job.id {
            return job;
        }
        if terminal {
            self.changed |= self.pending_transfer_job.as_ref() != Some(&job);
            self.pending_transfer_job = Some(job.clone());
            let previous = self.jobs.rows.iter().find(|row| row.id == job.id);
            job.head = previous
                .map(|row| row.head.clone())
                .unwrap_or_else(|| transfer.head(catalog));
            // The held head keeps the fields it was built from, never the finished line's receipt, so its language holds.
            job.at = previous.and_then(|row| row.at);
            (job.phase, job.receipt) = previous
                .map(|row| (row.phase.clone(), row.receipt.clone()))
                .unwrap_or_default();
            job.state = "running".into();
            job.undo = false;
        }
        if self.transfer_cancelling {
            job.state = "cancelling".into();
        }
        job
    }

    pub(super) fn transfer_jobs(
        &mut self,
        catalog: &I18n,
        jobs: Vec<flea::ui_logic_file_ops::JobRow>,
    ) -> bool {
        self.changed = false;
        let mut jobs: Vec<_> = jobs
            .into_iter()
            .map(|job| self.transfer_job(catalog, job))
            .collect();
        let transfer = &self.wire.transfer;
        if transfer.running
            && !jobs.iter().any(|job| job.id == transfer.id)
            && let Some(job) = self.jobs.rows.iter().find(|job| job.id == transfer.id)
        {
            jobs.push(job.clone());
        }
        let changed = self.jobs.snapshot(jobs);
        self.index_job_rows();
        self.writing_jobs
            .retain(|id| self.job_positions.contains_key(id));
        changed || self.changed
    }

    // An extract ends on its archive line, never a transfer reply, so that line ends the card and lets the held job row land.
    pub fn extract_done(&mut self, catalog: &I18n, id: u64) -> bool {
        let presented = self.wire.transfer.id == id;
        if !self
            .wire
            .queued
            .iter()
            .chain([&self.wire.transfer])
            .any(|t| t.extract && t.id == id)
        {
            return false;
        }
        self.close_stop_job(id);
        self.writing_jobs.remove(&id);
        self.wire.finish(id);
        if presented {
            self.card_ended(catalog);
        }
        self.changed = true;
        true
    }

    // The card's transfer ended: its held row lands, its cancel ends, the next queued transfer takes the status line.
    fn card_ended(&mut self, catalog: &I18n) {
        self.release_transfer_job();
        self.transfer_cancelling = false;
        self.sticky = if self.wire.transfer.running {
            lines::progress_line(catalog, &self.wire.transfer)
        } else {
            String::new()
        };
    }

    fn release_transfer_job(&mut self) {
        if let Some(job) = self.pending_transfer_job.take() {
            self.update_job_row(job);
        }
    }

    pub(super) fn transfer_done(
        &mut self,
        catalog: &I18n,
        done: &flea::ui_logic_file_ops::TransferDone,
    ) {
        self.close_stop_job(done.id);
        self.writing_jobs.remove(&done.id);
        if self.emptying.finish(done.id) {
            return;
        }
        let presented = self.wire.transfer.id == done.id;
        if let transfer::Fold::Done { transfer, error } = self.wire.done(done.id, done.failed) {
            if presented {
                self.card_ended(catalog);
            }
            let undo = self
                .jobs
                .rows
                .iter()
                .find(|job| job.id == done.id && jobs::state(job) == jobs::State::Done)
                .map(|job| job.undo);
            let mut line = lines::done_line(catalog, &self.preset, &transfer, done);
            if undo == Some(false) {
                let hint = flea::ui_logic_file_ops::undo_hint(catalog, &self.preset);
                if let Some(receipt) = line.strip_suffix(&hint).filter(|_| !hint.is_empty()) {
                    line = receipt.to_owned();
                }
            }
            self.transfer_receipt = undo.map(|_| Receipt::new(catalog, &self.preset, &line));
            // A transfer that failed anywhere keeps its errors: its receipt waits behind them.
            if error {
                self.say(line.clone(), true);
            }
            if done.failed > 0 {
                self.say_behind(line);
            } else {
                self.say(line, false);
            }
        }
    }

    // The dd pair: the first press arms and says so, the second inside ARM_MS trashes.
    pub fn trash_key(&mut self, catalog: &I18n, rows: usize, now: u64) -> Option<String> {
        match self.arm.press(now) {
            trash::Press::Armed => Some(trash::trash_prompt(catalog, &self.preset, rows)),
            trash::Press::Act => None,
        }
    }

    // What the IPC reader reports for the collision card.
    pub fn collide_state(&self) -> String {
        let quote = |s: &str| collide::text(s);
        match &self.dialog {
            Some(Dialog::Collide {
                title,
                names,
                more,
                merge,
                focus,
            }) => {
                let names: Vec<&str> = names.iter().map(|n| n.name.as_str()).collect();
                let buttons: Vec<String> = collide::shown(*merge)
                    .iter()
                    .map(|b| quote(b.wire()))
                    .collect();
                format!(
                    "{{\"opened\":true,\"state\":{},\"title\":{},\"names\":{},\"more\":{},\"focus\":{},\"buttons\":[{}]}}",
                    quote(self.collide.state()),
                    quote(title),
                    collide::texts(&names),
                    quote(more),
                    quote(focus.wire()),
                    buttons.join(",")
                )
            }
            _ => format!(
                "{{\"opened\":false,\"state\":{}}}",
                quote(self.collide.state())
            ),
        }
    }
}
