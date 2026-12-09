// Construction of the shared walk probes, including the test seams.
use super::{Arc, AtomicBool, AtomicUsize, Mutex, WalkProbes};

impl WalkProbes {
    pub(crate) fn new() -> WalkProbes {
        WalkProbes {
            opened: AtomicUsize::new(0),
            cancel: Arc::new(AtomicBool::new(false)),
            progress_pending: AtomicBool::new(false),
            indexed: AtomicUsize::new(0),
            watch: Mutex::new(None),
            #[cfg(test)]
            hold: Arc::default(),
            #[cfg(test)]
            read_hold: Arc::new(Mutex::new(None)),
            #[cfg(test)]
            remote_reads: AtomicUsize::new(0),
            #[cfg(test)]
            body: Mutex::new(None),
            #[cfg(test)]
            landing_sent: AtomicBool::new(false),
            #[cfg(test)]
            prior_load: Mutex::new(None),
        }
    }

    pub(super) fn notify_walked(&self, events: &crate::backend::events::Sender<crate::backend::events::Event>) -> bool {
        // A pending wake also observes the final walk state, published before this swap.
        self.progress_pending.swap(true, super::Ordering::AcqRel)
            || events.send(crate::backend::events::Event::SearchWalked).is_ok()
    }
}
