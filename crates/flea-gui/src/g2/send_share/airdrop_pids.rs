//! Each AirDrop long run under its generation, held by a pidfd, so Stop signals only the run still current.
#[path = "airdrop_pids_reap.rs"]
mod reap;
#[path = "airdrop_pids_sys.rs"]
mod sys;
use super::airdrop::Proc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::Duration;
pub(super) use sys::SIGTERM;
use sys::{
    close, getpid, gettid, poll, raise, send, send_pid, signal, syscall, terminate, terminate_pid,
    tgkill, wait_all, waitid, PollFd, POLLIN, SIGHUP, SIGINT, SIGKILL, SIG_DFL, SLOTS,
    SYS_PIDFD_OPEN,
};
#[cfg(test)]
use sys::{kill, set_signal_hook};

// How long a quit or a SIGTERM waits for the CLI to release its lease before Flea goes on.
pub const TEARDOWN: Duration = Duration::from_secs(5);
// Window-close grace matches the CLI's 30 s Wi-Fi restore budget plus margin before escalating to SIGKILL.
const CLOSE_GRACE: Duration = Duration::from_secs(35);
const REAP: Duration = Duration::from_millis(20);

// Every live run's pidfd, for the signal handler, which may take no lock.
static LIVE: [AtomicI32; SLOTS] = [const { AtomicI32::new(-1) }; SLOTS];
static HANDLER: Once = Once::new();

// A run's pidfd once its thread has spawned it, and whether a Stop or a closing window came first.
#[derive(Default)]
pub(crate) struct Run {
    pidfd: Option<i32>,
    // Only on a kernel without pidfd_open: the pid, until the run's thread reaps it.
    pid: Option<u32>,
    stopped: bool,
    // Close grace already elapsed before this run finished spawning, so late startup escalates directly to SIGKILL.
    escalated: bool,
    // Its thread has reaped it, or never got to spawn it.
    exited: bool,
}

pub(crate) type Held = Arc<Mutex<Run>>;

// The current run of each kind, then the radio a Stop sent into its give-back, held until its exit.
#[derive(Default)]
pub(crate) struct Pids {
    live: [Option<(u64, Held)>; Proc::ALL.len()],
    stopping_radio: Option<(u64, Held)>,
    #[cfg(test)]
    fail_reap_spawn: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl Pids {
    #[cfg(test)]
    pub(crate) fn fail_reap_spawn(&mut self, triggered: Arc<std::sync::atomic::AtomicBool>) {
        self.fail_reap_spawn = Some(triggered);
    }

    // Claimed before the spawn, so a Stop that comes first still reaches the run.
    pub(super) fn claim(&mut self, proc: Proc, generation: u64) -> Held {
        let run = Held::default();
        self.live[proc as usize] = Some((generation, run.clone()));
        run
    }

    pub(super) fn stop(&mut self, proc: Proc) {
        if let Some((generation, held)) = self.live[proc as usize].take() {
            if proc == Proc::Radio {
                self.stopping_radio = Some((generation, held.clone()));
            }
            let mut run = held.lock().unwrap_or_else(PoisonError::into_inner);
            run.stopped = true;
            if let Some(pidfd) = run.pidfd {
                terminate(pidfd);
            } else if let Some(pid) = run.pid {
                terminate_pid(pid);
            }
        }
    }

    pub(super) fn ended(&mut self, proc: Proc, generation: u64) {
        if self.live[proc as usize]
            .as_ref()
            .is_some_and(|(held, _)| *held == generation)
        {
            self.live[proc as usize] = None;
        }
        if proc == Proc::Radio
            && self
                .stopping_radio
                .as_ref()
                .is_some_and(|(held, _)| *held == generation)
        {
            self.stopping_radio = None;
        }
    }
}

pub(super) fn started(run: &Held, pid: u32) {
    started_inner(run, pid, true);
}

#[cfg(test)]
pub(super) fn started_fallback(run: &Held, pid: u32) {
    started_inner(run, pid, false);
}

// Records the child before reaping; a run stopped or escalated before it started is signalled at once.
fn started_inner(run: &Held, pid: u32, allow_pidfd: bool) {
    let mut run = run.lock().unwrap_or_else(PoisonError::into_inner);
    let signum = if run.escalated { SIGKILL } else { SIGTERM };
    // SAFETY: pidfd_open takes a pid and no flags and returns a new descriptor or -1.
    let fd = if allow_pidfd {
        unsafe { syscall(SYS_PIDFD_OPEN, i64::from(pid), 0i64) }
    } else {
        -1
    };
    if fd < 0 {
        let error = std::io::Error::last_os_error();
        eprintln!("flea: AirDrop holds CLI process {pid} by its pid alone: {error}");
        run.pid = Some(pid);
        if run.stopped || run.escalated {
            send_pid(pid, signum);
        }
        return;
    }
    let fd = fd as i32;
    run.pidfd = Some(fd);
    let tracked = track(&LIVE, fd);
    if !tracked {
        eprintln!("flea: AirDrop ends CLI process {pid}: {SLOTS} runs are already live");
    }
    arm();
    if run.stopped || run.escalated || !tracked {
        send(fd, signum);
    }
}

// False when every slot is taken: a quit could then not reach the run to give Wi-Fi back.
fn track(slots: &[AtomicI32], fd: i32) -> bool {
    slots.iter().any(|slot| {
        slot.compare_exchange(-1, fd, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    })
}

// Reaps the child; in the non-pidfd fallback path, wait and clearing `pid` serialize under the run lock.
pub(super) fn wait_and_reap(run: &Held, child: &mut std::process::Child) -> Option<i32> {
    wait_and_reap_status(run, child).and_then(|status| status.code())
}

pub(super) fn wait_and_reap_status(
    run: &Held,
    child: &mut std::process::Child,
) -> Option<std::process::ExitStatus> {
    let fallback_pid = {
        let guard = run.lock().unwrap_or_else(PoisonError::into_inner);
        guard.pidfd.is_none().then_some(guard.pid).flatten()
    };
    let Some(pid) = fallback_pid else {
        let status = child.wait().ok();
        reaped(run);
        return status;
    };
    loop {
        let mut info = [0u64; 16];
        // SAFETY: pid is this thread's unreaped child; info provides 128-byte aligned storage for Linux siginfo_t.
        let rc = unsafe { waitid(1, pid, info.as_mut_ptr().cast(), 4 | 0x0100_0000) };
        if rc != 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        let mut guard = run.lock().unwrap_or_else(PoisonError::into_inner);
        match child.try_wait() {
            Ok(Some(status)) => {
                (guard.pid, guard.exited) = (None, true);
                return Some(status);
            }
            Ok(None) => {
                drop(guard);
                if rc != 0 {
                    std::thread::sleep(REAP);
                }
            }
            Err(_) => {
                (guard.pid, guard.exited) = (None, true);
                return None;
            }
        }
    }
}

// The run's thread reaped its child; the pidfd closes under the lock, so no later Stop can reach anything.
pub(super) fn reaped(run: &Held) {
    let mut run = run.lock().unwrap_or_else(PoisonError::into_inner);
    run.pid = None;
    run.exited = true;
    if let Some(fd) = run.pidfd.take() {
        forget(fd);
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Some(fd) = self.pidfd.take() {
            forget(fd);
        }
    }
}

fn forget(fd: i32) {
    for slot in &LIVE {
        let _ = slot.compare_exchange(fd, -1, Ordering::SeqCst, Ordering::SeqCst);
    }
    // SAFETY: the descriptor is this run's own pidfd, closed once.
    unsafe { close(fd) };
}

// Every live run in the process gets SIGTERM, then a bounded wait for AirDrop teardown.
pub fn teardown(within: Duration) {
    let mut fds = [-1; SLOTS];
    for (fd, slot) in fds.iter_mut().zip(&LIVE) {
        *fd = slot.load(Ordering::SeqCst);
        if *fd >= 0 {
            terminate(*fd);
        }
    }
    wait_all(&fds, within);
}

// Flea stopped by a signal writes the stops still pending and tears its AirDrop runs down first, then dies by that same signal.
extern "C" fn on_signal(signum: i32) {
    // A thread writing a stop would wait here for itself, so any other thread hands the signal to the main one.
    // SAFETY: getpid, gettid and tgkill are plain system calls without pointers, so they are async-signal-safe.
    unsafe {
        let pid = getpid();
        if gettid() != pid && tgkill(pid, pid, signum) == 0 {
            return;
        }
    }
    super::airdrop_shared::settle_stops();
    teardown(TEARDOWN);
    // SAFETY: signal and raise are async-signal-safe; the default action ends the process as the signal meant to.
    unsafe {
        signal(signum, SIG_DFL);
        raise(signum);
    }
}

// The handler goes in once an AirDrop run starts, a stop is asked or Receiving is set to On, whichever comes first.
pub(super) fn arm() {
    HANDLER.call_once(install);
}

// Only a signal still at its default is taken, so a handler or an ignore set elsewhere stays in place.
fn install() {
    for signum in [SIGTERM, SIGINT, SIGHUP] {
        // SAFETY: on_signal is an extern "C" fn(i32) doing only async-signal-safe work.
        let before = unsafe { signal(signum, on_signal as *const () as usize) };
        if before != SIG_DFL {
            // SAFETY: puts back the handler signal() just returned.
            unsafe { signal(signum, before) };
        }
    }
}

// Whether a run holds nothing any more. A run whose thread died before spawning it has no other holder.
fn gone(held: &Held) -> bool {
    let run = held.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(fd) = run.pidfd else {
        return run.exited || Arc::strong_count(held) == 1;
    };
    let mut exit = PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    };
    // SAFETY: one live entry and no wait; the run's lock keeps its descriptor open.
    unsafe { poll(&mut exit, 1, 0) > 0 }
}

// Escalates to SIGKILL through the run's pidfd (or pid fallback) if SIGTERM did not exit it within its close grace.
pub(super) fn force_kill(held: &Held) {
    let mut run = held.lock().unwrap_or_else(PoisonError::into_inner);
    run.escalated = true;
    if run.exited {
        return;
    }
    if let Some(pidfd) = run.pidfd {
        send(pidfd, SIGKILL);
    } else if let Some(pid) = run.pid {
        send_pid(pid, SIGKILL);
    }
}

impl Pids {
    // A closing window signals its runs and goes on at once. What `leave` returns, the radio's lock, is held off this
    // thread until every run has exited, one already stopping included.
    pub(super) fn close<T: Send + 'static>(&mut self, leave: impl FnOnce() -> T + Send + 'static) {
        self.close_within_with_executor(CLOSE_GRACE, None, leave);
    }

    pub(super) fn close_with_executor<T: Send + 'static>(
        &mut self,
        executor: Option<gpui::BackgroundExecutor>,
        leave: impl FnOnce() -> T + Send + 'static,
    ) {
        self.close_within_with_executor(CLOSE_GRACE, executor, leave);
    }

    #[cfg(test)]
    pub(super) fn close_within<T: Send + 'static>(
        &mut self,
        grace: Duration,
        leave: impl FnOnce() -> T + Send + 'static,
    ) {
        self.close_within_with_executor(grace, None, leave);
    }

    pub(super) fn close_within_with_executor<T: Send + 'static>(
        &mut self,
        grace: Duration,
        executor: Option<gpui::BackgroundExecutor>,
        leave: impl FnOnce() -> T + Send + 'static,
    ) {
        let mut runs: Vec<Held> = self
            .stopping_radio
            .take()
            .into_iter()
            .map(|(_, run)| run)
            .collect();
        runs.extend(self.live.iter().flatten().map(|(_, run)| run.clone()));
        for proc in Proc::ALL {
            self.stop(proc);
        }
        self.stopping_radio = None;
        if runs.is_empty() {
            drop(leave());
            return;
        }
        #[cfg(test)]
        let fail_spawn = self.fail_reap_spawn.take();
        reap::dispatch(
            runs,
            grace,
            executor,
            leave,
            #[cfg(test)]
            fail_spawn,
        );
    }
}

impl Drop for Pids {
    fn drop(&mut self) {
        self.close(|| ());
    }
}

#[cfg(test)]
#[path = "airdrop_pids_tests.rs"]
pub(super) mod tests;
