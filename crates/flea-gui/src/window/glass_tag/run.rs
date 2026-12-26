//! The hyprctl chain and Hyprland's event socket, run off the UI thread; the decisions come from glass_tag.
pub(crate) use super::sources::Sources;
use super::{
    lua_exit_rule, lua_owned_rule, own_addresses, parse_props, plan, rule_step, Action, Mode,
    Premap, RULE,
};
use hyprctl::eval_unavailable;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

// A request that lands mid-pass waits this long, then asks again, as the QML tagger's rerun timer does.
const RERUN_GAP: Duration = Duration::from_millis(100);
// Bound each hyprctl call so a wedged compositor never stalls pass_gate or leaks a child.
const HYPRCTL_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const HYPRCTL_MAX_BYTES: usize = 2 * 1024 * 1024;
// One warning per process, so a missing hyprctl or socket is never retried into a log storm.
static WARNED: AtomicBool = AtomicBool::new(false);

// What follows the running pass; one is queued at a time, however many requests land meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Rerun {
    #[default]
    None,
    Later,
    // This app's window opened mid-pass, so the next pass starts as this one ends, with no gap.
    Now,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) busy: bool,
    pub(crate) rerun: Rerun,
    // Shutdown blocks queued passes from enabling the rule after cleanup.
    pub(crate) stopped: bool,
    pub(crate) tagged: BTreeSet<String>,
    // Whether this process last enabled (Some(true)) or disabled its Glassy rule; None until its first eval.
    pub(crate) ruled: Option<bool>,
    // The glass inputs the window last applied, so only a change among them asks for a pass.
    pub(crate) followed: Option<crate::window::glass::Inputs>,
    // Told under the lock that clears busy, so a test can tell a pass that ended from one never started.
    #[cfg(test)]
    pub(crate) ended: Option<std::sync::mpsc::Sender<()>>,
}

// Clears busy when the pass ends, or when its thread never starts, so a later request still runs.
struct Idle(Tagger);

impl Drop for Idle {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.busy = false;
        #[cfg(test)]
        if let Some(ended) = &state.ended {
            let _ = ended.send(());
        }
        if state.rerun == Rerun::Now {
            state.rerun = Rerun::None;
            drop(state);
            self.0.retag();
        }
    }
}

/// One process's tagger, with its pid, the hyprctl program, the files it reads and the windows it tagged.
#[derive(Clone)]
pub(crate) struct Tagger {
    pid: u32,
    hyprctl: OsString,
    // Hyprland's own control socket, set only for the session's real compositor.
    control: Option<PathBuf>,
    sources: Sources,
    timeout: Duration,
    state: Arc<Mutex<State>>,
    pass_gate: Arc<Mutex<()>>,
}

impl Tagger {
    pub(crate) fn new(pid: u32, hyprctl: OsString, sources: Sources) -> Self {
        Self {
            pid,
            hyprctl,
            control: None,
            sources,
            timeout: HYPRCTL_TIMEOUT,
            state: Arc::default(),
            pass_gate: Arc::default(),
        }
    }

    /// Asks the compositor over its control socket first, which spares a hyprctl process per question.
    pub(super) fn with_control(mut self, socket: PathBuf) -> Self {
        self.control = Some(socket);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a pass now, or while one runs asks again after RERUN_GAP.
    pub(crate) fn retag(&self) {
        self.retag_with(None);
    }

    fn retag_with(&self, premap: Option<async_channel::Sender<()>>) {
        let mut state = self.lock();
        if state.stopped {
            return;
        }
        if state.busy {
            if state.rerun == Rerun::None {
                state.rerun = Rerun::Later;
                drop(state);
                self.rerun_later();
            }
            return;
        }
        state.busy = true;
        drop(state);
        let idle = Idle(self.clone());
        let _ = std::thread::Builder::new()
            .name("flea-glass-tag".into())
            .spawn(move || {
                idle.0.pass_with(premap);
                drop(idle);
            });
    }

    /// Starts a pass now, or right behind the one running; an opening window cannot wait out RERUN_GAP.
    pub(crate) fn retag_now(&self) {
        let mut state = self.lock();
        if state.busy {
            state.rerun = Rerun::Now;
            return;
        }
        drop(state);
        self.retag();
    }

    /// Starts the first pass with a map gate only if it might enable a Glassy rule.
    pub(super) fn first_pass(&self, inputs: crate::window::glass::Inputs) -> Premap {
        let mut state = self.lock();
        state.followed = Some(inputs);
        let first = state.ruled.is_none();
        drop(state);
        // The pass decides from these same files; the launch reader ignores a toggle over 64 KiB.
        let needs_gate = first && self.sources.mode() == Mode::Glassy;
        if !needs_gate {
            self.retag();
            return Premap::default();
        }
        let (done, ready) = async_channel::bounded(1);
        self.retag_with(Some(done));
        Premap(Some(ready))
    }

    /// Asks for a pass when the window's glass inputs changed, as a live shell.toml alpha edit does; Hyprland sends no event for it.
    pub(crate) fn follow(&self, inputs: crate::window::glass::Inputs) {
        if self.lock().followed.replace(inputs) != Some(inputs) {
            self.retag();
        }
    }

    fn rerun_later(&self) {
        let again = self.clone();
        let spawned = std::thread::Builder::new()
            .name("flea-glass-rerun".into())
            .spawn(move || {
                std::thread::sleep(RERUN_GAP);
                again.lock().rerun = Rerun::None;
                again.retag();
            });
        if spawned.is_err() {
            self.lock().rerun = Rerun::None;
        }
    }

    #[cfg(test)]
    pub(crate) fn pass(&self) {
        self.pass_with(None);
    }

    /// Each pass handles the Glassy rule, then probes clients and dispatches tags.
    fn pass_with(&self, premap: Option<async_channel::Sender<()>>) {
        let _pass = self
            .pass_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.lock().stopped {
            return;
        }
        let (mode, uses_default, glassy) = self.sources.read();
        // A parsed rule implies Glassy mode. Keep the compositor at 1 when Flea paints its own glass.
        let wanted = glassy.and_then(|rule| {
            if !uses_default {
                return rule
                    .global
                    .filter(|&(active, inactive)| active < 1. || inactive < 1.)
                    .map(|_| (1., 1.));
            }
            let paints_glass = self
                .lock()
                .followed
                .is_some_and(|input| input.chrome_inks.is_some());
            Some(if paints_glass {
                (1., 1.)
            } else {
                rule.preferred
            })
        });
        if wanted.is_some() && self.lock().ruled.is_none() {
            self.set_rule(wanted);
        }
        // Closing the one-shot releases the map before cleanup or any client queries.
        drop(premap);
        if wanted.is_none() && rule_step(wanted, &[], self.lock().ruled).is_some() {
            self.set_rule(None);
        }
        let Some(clients) = self.query(&["clients", "-j"]) else {
            return;
        };
        let addresses = own_addresses(&clients, self.pid);
        if addresses.is_empty() {
            return;
        }
        let mut probe = String::new();
        for address in &addresses {
            let window = format!("address:{address}");
            let opacity = self.query(&["getprop", window.as_str(), "opacity"]);
            let inactive = self.query(&["getprop", window.as_str(), "opacity_inactive"]);
            let line = format!(
                "{address} {} {}\n",
                opacity.unwrap_or_default().trim(),
                inactive.unwrap_or_default().trim()
            );
            probe.push_str(&line);
        }
        let tagged = self.lock().tagged.clone();
        let mut outcome = plan(&probe, mode, uses_default, &tagged);
        // Only a dispatch Hyprland ran changes the record, so a refused one is planned again on the next pass.
        for (address, action) in outcome.changes {
            let add = action == Action::Add;
            if !self.dispatch(&address, add) {
                if add {
                    outcome.tagged.remove(&address);
                } else {
                    outcome.tagged.insert(address);
                }
            }
        }
        self.lock().tagged = outcome.tagged;
        if wanted.is_none() {
            return;
        }
        let windows: Vec<_> = probe.lines().filter_map(parse_props).collect();
        let ruled = self.lock().ruled;
        if let Some(opacity) = rule_step(wanted, &windows, ruled) {
            self.set_rule(opacity);
        }
    }

    /// Waits for an in-flight pass, then lets Hyprland atomically retire this process's ownership.
    pub(crate) fn stop(&self) {
        let _pass = self
            .pass_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.lock().stopped = true;
        if self.lock().ruled != Some(true) {
            return;
        }
        self.eval_rule(&lua_exit_rule(self.pid), false);
    }

    /// Runs `stop` off the caller thread and gives up after `timeout` if a pass is wedged.
    pub(crate) fn stop_within(&self, timeout: Duration) -> bool {
        self.lock().stopped = true;
        let tagger = self.clone();
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("flea-glass-stop".into())
            .spawn(move || {
                tagger.stop();
                let _ = done_tx.send(());
            });
        spawned.is_ok() && done_rx.recv_timeout(timeout).is_ok()
    }

    fn set_rule(&self, opacity: Option<(f64, f64)>) {
        self.eval_rule(&lua_owned_rule(self.pid, opacity), opacity.is_some());
    }

    fn eval_rule(&self, lua: &str, enabled: bool) {
        // Ownership chunks start with a Lua comment, so stop hyprctl parsing that payload as a flag.
        match self.dispatched(&["eval", "--", lua]) {
            Ok(()) => self.lock().ruled = Some(enabled),
            // A host without eval has no Lua rule to disable; Glassy enablement still needs to succeed.
            Err(reply) if !enabled && eval_unavailable(&reply) => {}
            Err(reply) => warn_once(&format!("hyprctl eval did not set {RULE}: {reply}")),
        }
    }
}

pub(crate) fn warn_once(message: &str) {
    if !WARNED.swap(true, Ordering::Relaxed) {
        eprintln!("flea-gui: window transparency tag skipped: {message}");
    }
}

#[path = "hyprctl.rs"]
mod hyprctl;

#[cfg(test)]
#[path = "premap_tests.rs"]
mod premap_tests;

#[cfg(test)]
#[path = "stop_tests.rs"]
mod stop_tests;
