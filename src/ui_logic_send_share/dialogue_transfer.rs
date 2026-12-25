//! The transfer half of the LocalSend card: request/job identity and the terminal verdict.
use super::{Dialogue, Effect, Phase};

impl Dialogue {
    /// The host queued the send under `request`; the card keeps it for the matching verdict.
    pub fn sent(&mut self, request: u64) {
        if self.phase != Phase::Sending {
            return;
        }
        self.request = request;
        self.job = None;
    }

    /// The backend's roots line names the job that can be cancelled with this request.
    pub fn bind_job(&mut self, request: u64, job: u64) -> bool {
        if self.request == 0 || request != self.request || self.job == Some(job) {
            return false;
        }
        self.job = Some(job);
        true
    }

    /// A dispatch refusal never became a backend transfer.
    pub fn stall(&mut self, note: String) {
        self.phase = Phase::Failed;
        self.note = note;
        self.request = 0;
        self.job = None;
        self.peer.clear();
        self.peer_id.clear();
    }

    /// Success closes the card. A failure stays readable and can be retried or dismissed.
    pub fn verdict(&mut self, ok: bool, reason: String) -> Vec<Effect> {
        if self.phase != Phase::Sending {
            return Vec::new();
        }
        self.request = 0;
        self.job = None;
        self.peer.clear();
        self.peer_id.clear();
        if ok {
            self.opened = false;
            return vec![Effect::Closed];
        }
        self.phase = Phase::Failed;
        self.note = reason;
        Vec::new()
    }

    pub fn backend_gone(&mut self) -> Vec<Effect> {
        if !self.opened {
            return Vec::new();
        }
        self.opened = false;
        vec![Effect::Closed]
    }
}
