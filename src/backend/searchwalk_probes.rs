// Construction of the shared walk probes, including the test seams.
use super::{Arc, AtomicBool, AtomicUsize, Mutex};
use crate::backend::events::{Event, Sender};
use std::sync::OnceLock;

pub(crate) struct WalkProbes {
    pub opened: AtomicUsize,
    pub cancel: Arc<AtomicBool>,
    pub(super) progress_pending: AtomicBool,
    pub(super) progress_events: OnceLock<Sender<Event>>,
    pub(super) indexed: AtomicUsize,
    pub(super) next_hold_wake: AtomicUsize,
    pub(crate) watch: Mutex<Option<Arc<crate::backend::searchwatch::Core>>>,
    pub(crate) refreshed_body: Mutex<Option<String>>,
    pub(crate) root_info: OnceLock<(u64, bool)>,
    #[cfg(test)]
    pub(crate) root_bound_calls: AtomicUsize,
    #[cfg(test)]
    pub(crate) root_hold: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    #[cfg(test)]
    pub(crate) skip_progress_ticks: bool,
    // Test seam: parks this walk alone once it has opened `at` directories, until released.
    #[cfg(test)]
    pub(crate) hold: Arc<Mutex<Option<crate::backend::searchwalkhold::WalkHold>>>,
    #[cfg(test)]
    pub(crate) read_hold: Arc<Mutex<Option<crate::backend::searchwalkhold::ReadHold>>>,
    #[cfg(test)]
    pub(crate) remote_reads: AtomicUsize,
    #[cfg(test)]
    pub(crate) body: Mutex<Option<String>>,
    #[cfg(test)]
    pub(crate) mountinfo_refresh: Option<Box<dyn Fn() -> String + Send + Sync>>,
    #[cfg(test)]
    pub(crate) landing_sent: AtomicBool,
    #[cfg(test)]
    pub(crate) close_trim: Mutex<Option<Box<dyn Fn() + Send>>>,
    // Test seam: the prior load this open reads instead of the process's own.
    #[cfg(test)]
    pub(crate) prior_load: Mutex<Option<&'static crate::backend::searchprior::Load>>,
    #[cfg(test)]
    pub(crate) gio_bin: Mutex<Option<String>>,
    #[cfg(test)]
    pub(crate) gio_timeout: Mutex<Option<std::time::Duration>>,
}

impl WalkProbes {
    pub(crate) fn new() -> WalkProbes {
        WalkProbes {
            opened: AtomicUsize::new(0),
            cancel: Arc::new(AtomicBool::new(false)),
            progress_pending: AtomicBool::new(false),
            progress_events: OnceLock::new(),
            indexed: AtomicUsize::new(0),
            next_hold_wake: AtomicUsize::new(crate::backend::searchhold::EARLY_RELEASE_INDEXED),
            watch: Mutex::new(None),
            refreshed_body: Mutex::new(None),
            root_info: OnceLock::new(),
            #[cfg(test)]
            root_bound_calls: AtomicUsize::new(0),
            #[cfg(test)]
            root_hold: Mutex::new(None),
            #[cfg(test)]
            skip_progress_ticks: false,
            #[cfg(test)]
            hold: Arc::default(),
            #[cfg(test)]
            read_hold: Arc::new(Mutex::new(None)),
            #[cfg(test)]
            remote_reads: AtomicUsize::new(0),
            #[cfg(test)]
            body: Mutex::new(None),
            #[cfg(test)]
            mountinfo_refresh: None,
            #[cfg(test)]
            landing_sent: AtomicBool::new(false),
            #[cfg(test)]
            close_trim: Mutex::new(None),
            #[cfg(test)]
            prior_load: Mutex::new(None),
            #[cfg(test)]
            gio_bin: Mutex::new(None),
            #[cfg(test)]
            gio_timeout: Mutex::new(None),
        }
    }

    pub(super) fn refresh_mountinfo(&self) -> String {
        #[cfg(test)]
        if let Some(refresh) = &self.mountinfo_refresh {
            return refresh();
        }
        crate::backend::mountinfo::read_body()
    }

    #[cfg(test)]
    pub(crate) fn observe_close_trim(&self) {
        if let Some(probe) = self.close_trim.lock().unwrap().as_ref() {
            probe();
        }
    }

    pub(super) fn notify_progress(&self, events: &crate::backend::events::Sender<crate::backend::events::Event>) -> bool {
        self.progress_pending.swap(true, super::Ordering::AcqRel)
            || events.send(crate::backend::events::Event::SearchWalked).is_ok()
    }
}

impl WalkProbes {
    pub(in crate::backend) fn gio_bin(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.gio_bin.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() { return b; }
        crate::backend::gvfslist::gio_bin()
    }
    pub(in crate::backend) fn gio_timeout(&self) -> std::time::Duration {
        #[cfg(test)]
        if let Some(t) = *self.gio_timeout.lock().unwrap_or_else(std::sync::PoisonError::into_inner) { return t; }
        crate::backend::gvfslist::GIO_TIMEOUT
    }
}
