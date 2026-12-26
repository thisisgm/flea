// The flash slot and its answer channel, carried into the loop beside the transfer state.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// One flash runs at a time per backend; transfers keep their own slot beside it.
pub struct Slot(Mutex<Option<(usize, Arc<AtomicBool>)>>);

impl Slot {
    pub fn new() -> Slot {
        Slot(Mutex::new(None))
    }

    pub(crate) fn claim(&self, id: usize) -> Option<Arc<AtomicBool>> {
        let mut held = self.0.lock().ok()?;
        if held.is_some() {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        *held = Some((id, Arc::clone(&flag)));
        Some(flag)
    }

    pub fn running(&self) -> Option<usize> {
        self.0.lock().ok().and_then(|held| held.as_ref().map(|(id, _)| *id))
    }

    pub fn cancel(&self, id: usize) {
        if let Ok(held) = self.0.lock()
            && let Some((running, flag)) = held.as_ref()
                && *running == id {
                    flag.store(true, Ordering::Relaxed);
                }
    }

    pub(crate) fn finish(&self, id: usize) {
        if let Ok(mut held) = self.0.lock()
            && held.as_ref().is_some_and(|(running, _)| *running == id) {
                *held = None;
            }
    }
}

// Short shutdown bound for flashimage probes: local probes flush before quit, hung remotes never hold exit for DRAIN_LIMIT.
const PROBE_DRAIN_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

// One line the flash worker sends back; terminal releases the slot, the rest only print.
pub struct FlashMsg {
    pub id: usize,
    pub line: String,
    pub terminal: bool,
    pub probe: bool,
}

impl FlashMsg {
    pub(crate) fn probe(line: String) -> FlashMsg {
        FlashMsg { id: 0, line, terminal: false, probe: true }
    }
}

pub struct Ctx {
    pub slot: Slot,
    pub tx: super::lazy::DeferredSender<FlashMsg>,
    probe: Option<super::run::mailbox::Worker<String>>,
    probes_out: usize,
    probe_drain_limit: std::time::Duration,
}

impl Ctx {
    pub fn new(tx: std::sync::mpsc::Sender<FlashMsg>) -> Ctx {
        Ctx {
            slot: Slot::new(),
            tx: tx.into(),
            probe: None,
            probes_out: 0,
            probe_drain_limit: PROBE_DRAIN_LIMIT,
        }
    }

    pub(crate) fn probes_out(&self) -> usize {
        self.probes_out
    }

    pub(crate) fn probe_drain_limit(&self) -> std::time::Duration {
        self.probe_drain_limit
    }

    // One lazy probe worker: a newer flashimage replaces one that has not started yet.
    pub(crate) fn enqueue_probe(&mut self, path: String) {
        let worker = self.probe.get_or_insert_with(|| {
            let tx = self.tx.clone();
            super::run::mailbox::Worker::start(1, move |path: String| {
                let line = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    super::flashop::probe_line(&path)
                }))
                .unwrap_or_else(|_| super::flash::flashimage_line(&path, "", 0, 0, false, ""));
                let _ = tx.send(FlashMsg::probe(line));
            })
        });
        match worker.submit(Some("flashimage"), path) {
            Ok(None) => self.probes_out += 1,
            // The replaced job never ran, so its slot in probes_out transfers to the new probe.
            Ok(Some(_)) => {}
            Err(path) => {
                let line = super::flash::flashimage_line(&path, "", 0, 0, false, "");
                if self.tx.send(FlashMsg::probe(line)).is_ok() {
                    self.probes_out += 1;
                }
            }
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn set_probe_worker(&mut self, worker: super::run::mailbox::Worker<String>) {
        self.probe = Some(worker);
    }

    #[cfg(test)]
    pub(in crate::backend) fn set_probe_drain_limit(&mut self, limit: std::time::Duration) {
        self.probe_drain_limit = limit;
    }

    // One answer, written and flushed; a terminal line releases the slot, a probe lowers the drain count.
    pub fn report(&mut self, out: &mut impl std::io::Write, msg: &FlashMsg) {
        writeln!(out, "{}", msg.line).ok();
        out.flush().ok();
        if msg.probe {
            self.probes_out = self.probes_out.saturating_sub(1);
        }
        if msg.terminal {
            self.slot.finish(msg.id);
        }
    }
}

pub fn spawn_forwarder(rx: std::sync::mpsc::Receiver<FlashMsg>, tx: crate::backend::events::Sender<crate::backend::events::Event>) {
    std::thread::spawn(move || {
        for msg in rx {
            if tx.send(crate::backend::events::Event::Flash(msg)).is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_claim_while_one_runs_is_refused() {
        let slot = Slot::new();
        let _held = slot.claim(1).unwrap();
        assert!(slot.claim(2).is_none());
        assert_eq!(slot.running(), Some(1));
        slot.cancel(2);
        slot.finish(1);
        assert_eq!(slot.running(), None);
        assert!(slot.claim(2).is_some());
    }
}
