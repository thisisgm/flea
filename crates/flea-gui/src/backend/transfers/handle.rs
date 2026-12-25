//! Backend wrappers that record transfer lines and query active transfer paths.
use super::super::{Control, Failure, Writable};
use super::{Backend, Kind, Transfers};
use flea::json::field_str;
use std::sync::PoisonError;

impl Writable {
    fn newest(&self) -> Option<&str> {
        self.0.last().map(|(path, _)| path.as_str())
    }
}

impl Backend {
    /// Menu producer requests share the ordered backend pipe; a transfer is recorded before it can be answered.
    pub fn line(&self, line: String) -> Result<(), Failure> {
        if field_str(&line, "c").as_deref() == Some("formats") {
            self.formats_requests
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        let seq = self.lock().sent(&line, folders.newest());
        drop(folders);
        let write = self.lock().writes.sent(&line);
        let placed = self.place(Control::Line(line));
        if let Some(seq) = seq {
            let routed = placed.as_ref().map(|routed| *routed).map_err(drop);
            self.lock().placed(seq, routed);
        }
        // A plugin place or a stopped backend leaves the child nothing to answer.
        if let Some(command) = write.filter(|_| !matches!(placed, Ok(false))) {
            self.lock().writes.withdraw(command);
        }
        placed.map(drop)
    }

    /// Whether a transfer sent here and not yet refused or ended reads or writes under `volume`.
    pub fn transfers_on(&self, volume: &str) -> bool {
        self.lock().touch(volume)
    }

    pub(crate) fn transfers_where(&self, on: &dyn Fn(&str) -> bool) -> Option<Kind> {
        self.lock().touch_where(on)
    }

    pub(crate) fn transfer_paths(&self) -> Vec<(Kind, Vec<String>)> {
        let t = self.lock();
        let s = t
            .sent
            .iter()
            .map(|s| (s.kind, s.paths.iter().chain(&s.folder).cloned().collect()));
        let h = t
            .held
            .iter()
            .filter(|h| h.live)
            .map(|h| (h.kind, h.paths.clone()));
        s.chain(h).collect()
    }

    /// Whether anything sent here still transfers, archives, sends or writes.
    pub(crate) fn working(&self) -> bool {
        self.lock().working()
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Transfers> {
        self.transfers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A fixture backend has no worker, so a test hands it each reply the worker would read.
    #[cfg(test)]
    pub fn test_answered(&self, line: &str) {
        self.lock().answered(line);
    }
}
