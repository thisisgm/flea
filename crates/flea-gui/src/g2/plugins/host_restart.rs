//! Starts `flea --plugin-host` again after it dies, with a doubling delay and a hard budget.
use super::{Backend, Context, Host};
#[cfg(test)]
use super::{Event, Service};
use std::time::{Duration, Instant};

/// Restarts allowed in a row before the host stays down for the session.
pub(super) const RESTARTS: u32 = 5;
const FIRST_DELAY: Duration = Duration::from_secs(1);
const LAST_DELAY: Duration = Duration::from_secs(30);
/// A host that ran this long before it died starts the budget over.
const STEADY: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(super) struct Restart {
    crashes: u32,
    generation: u64,
    started: Option<Instant>,
    #[cfg(test)]
    pub(super) launch: Option<Box<dyn FnMut() -> Option<Backend>>>,
    /// How the attached host ended, for a test that waits on its answer.
    #[cfg(test)]
    ended: Option<String>,
    pending: Option<gpui::Task<()>>,
}

impl Restart {
    pub(super) fn attached(&mut self) -> u64 {
        self.attached_at(Instant::now())
    }

    fn attached_at(&mut self, now: Instant) -> u64 {
        self.generation += 1;
        self.started = Some(now);
        #[cfg(test)]
        {
            self.ended = None;
        }
        self.generation
    }

    /// Keeps the first reason; the Drained that follows a failure says less.
    #[cfg(test)]
    pub(super) fn note_end(&mut self, event: &Event) {
        if matches!(event, Event::Failed(_) | Event::Drained) {
            self.ended.get_or_insert_with(|| format!("{event:?}"));
        }
    }

    pub(super) fn is_current(&self, generation: u64) -> bool {
        self.generation == generation
    }

    // The delay before the next start, or None once the budget is spent.
    fn next_delay(&mut self) -> Option<Duration> {
        self.next_delay_at(Instant::now())
    }

    fn next_delay_at(&mut self, now: Instant) -> Option<Duration> {
        if self
            .started
            .take()
            .is_some_and(|at| now.duration_since(at) >= STEADY)
        {
            self.crashes = 0;
        }
        self.crashes += 1;
        (self.crashes <= RESTARTS).then(|| {
            FIRST_DELAY
                .saturating_mul(1 << (self.crashes - 1).min(16))
                .min(LAST_DELAY)
        })
    }
}

/// Why the application's plugin host is down, if the one last attached has ended.
#[cfg(test)]
pub(crate) fn test_ended(cx: &gpui::App) -> Option<String> {
    let service = cx.try_global::<Service>()?;
    service.0.read(cx).restart.ended.clone()
}

impl Host {
    pub(super) fn failed(&mut self, cx: &mut Context<Self>) {
        if self.backend.is_none() {
            return;
        }
        self.initial_list_pending = false;
        self.ready.clear();
        self.answers.clear();
        self.last_file_icons.clear();
        self.pending.clear();
        self.waiters.clear();
        // Flea's own providers need no owner process, so only the plugins it ran go with it.
        self.plugins
            .retain(|p| p.source == flea::ui_logic_plugin_settings::wire::Source::Builtin);
        self.tailnet.clear(self.next);
        self.mark_reads.clear();
        self.marks = std::sync::Arc::default();
        self.backend = None;
        cx.emit(super::Closed);
        cx.notify();
        self.schedule_restart(cx);
    }

    pub(crate) fn ensure_started(&mut self, cx: &mut Context<Self>) -> bool {
        // Once attached, a host that exits belongs to the bounded restart path.
        self.backend.is_some() || (self.restart.generation == 0 && self.start_backend(cx))
    }

    pub(super) fn start_backend(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(backend) = self.launch() else {
            return false;
        };
        self.initial_list_pending = true;
        self.attach(backend, cx);
        true
    }

    #[cfg(not(test))]
    fn launch(&mut self) -> Option<Backend> {
        let mut command = std::process::Command::new(crate::window::startup::binary());
        command.arg("--plugin-host");
        let list = super::wire::request_line(1, "list", "", Vec::new());
        Backend::start_with(command, list).ok()
    }

    #[cfg(test)]
    fn launch(&mut self) -> Option<Backend> {
        self.restart.launch.as_mut().and_then(|launch| launch())
    }

    pub(super) fn schedule_restart(&mut self, cx: &mut Context<Self>) {
        let Some(delay) = self.restart.next_delay() else {
            return;
        };
        self.restart.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |host, cx| {
                host.restart.pending = None;
                // A start that fails spends the budget too, so a missing binary stops after a few tries.
                if host.backend.is_none() && !host.start_backend(cx) {
                    host.schedule_restart(cx);
                }
            });
        }));
    }
}

#[cfg(test)]
#[path = "host_restart_tests.rs"]
mod tests;
