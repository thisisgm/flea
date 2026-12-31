//! The slots that hold running jobs, and the outside means to end one.
use super::sys::kill_group;
use super::{Control, Handle};
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, PoisonError, TryLockError};

pub(super) struct SpawnGuard<'a>(&'a Control);

impl Drop for SpawnGuard<'_> {
    fn drop(&mut self) {
        let mut active = self
            .0
            .spawning
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *active = false;
    }
}

impl Control {
    pub(super) fn child(&self) -> MutexGuard<'_, Option<u32>> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn begin_spawn(&self) -> SpawnGuard<'_> {
        let mut active = self.spawning.lock().unwrap_or_else(PoisonError::into_inner);
        *active = true;
        SpawnGuard(self)
    }

    fn try_kill_child(&self) -> Option<bool> {
        let guard = match self.child.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        if let Some(pid) = *guard {
            kill_group(pid);
            return Some(true);
        }
        Some(false)
    }

    /// Signals the group under the child lock without blocking; an in-flight spawn checks `kill` right after spawn().
    pub(super) fn kill(&self) {
        self.kill.store(true, Ordering::SeqCst);
        let _ = self.try_kill_child();
        self.bell.ring();
    }

    /// Nonblocking shutdown kill attempt: returns true once a live child is signalled or no spawn is in flight.
    pub(super) fn try_kill_nonblocking(&self) -> bool {
        self.kill.store(true, Ordering::SeqCst);
        let settled = match self.try_kill_child() {
            Some(true) => true,
            Some(false) => match self.spawning.try_lock() {
                Ok(active) => !*active,
                Err(TryLockError::Poisoned(error)) => !*error.into_inner(),
                Err(TryLockError::WouldBlock) => false,
            },
            None => false,
        };
        self.bell.ring();
        settled
    }
}

/// One running job per slot, each start numbered, so a late exit of an older job never clears a newer one.
#[derive(Default)]
pub struct Slot {
    run: u64,
    handle: Option<Handle>,
}

impl Slot {
    /// Holds a new job's handle and returns the number its exit must carry.
    pub fn start(&mut self, handle: Handle) -> u64 {
        self.run += 1;
        self.handle = Some(handle);
        self.run
    }

    pub fn handle(&self) -> Option<&Handle> {
        self.handle.as_ref()
    }

    /// Kills the held job and retires its number, so its exit is never taken as an answer.
    pub fn kill(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.kill();
        }
        self.run += 1;
    }

    /// Nonblocking shutdown kill attempt: clears this slot once settled, returning false while retrying a spawn.
    pub fn try_kill_nonblocking(&mut self) -> bool {
        let Some(handle) = self.handle.as_ref() else {
            return true;
        };
        if handle.try_kill_nonblocking() {
            self.handle = None;
            self.run += 1;
            true
        } else {
            false
        }
    }

    /// Kills the held job but keeps its number, so its exit still arrives as the current job's.
    pub fn stop(&self) {
        if let Some(handle) = &self.handle {
            handle.kill();
        }
    }

    /// True when job `run` is the one held, which then ends; false for an exit a later start or a kill retired.
    pub fn ended(&mut self, run: u64) -> bool {
        if run != self.run {
            return false;
        }
        self.handle = None;
        true
    }
}

/// Kills its job from a place that does not hold the handle.
pub(crate) struct Cancel(pub(super) Arc<Control>);

impl Cancel {
    pub(crate) fn kill(&self) {
        self.0.kill();
    }
}

/// Reads, from a test, whether the job behind a probed handle was killed.
#[cfg(test)]
pub struct KillProbe(pub(super) Arc<Control>);

#[cfg(test)]
impl KillProbe {
    pub fn killed(&self) -> bool {
        self.0.kill.load(Ordering::SeqCst)
    }
}

/// Test-only owned spawn guard that keeps `Control::spawning` active until dropped.
#[cfg(test)]
pub struct HeldSpawn(pub(super) Arc<Control>);

#[cfg(test)]
impl HeldSpawn {
    /// Publishes a spawned child pid under the child lock and releases the spawn guard.
    pub fn finish_with_pid(self, pid: u32) {
        *self.0.child() = Some(pid);
    }

    /// Holds both `spawning` and `child` mutexes on a helper thread until `release` fires (or 2 s watchdog).
    pub fn hold_locks_on_thread(
        &self,
    ) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<bool>) {
        let control = self.0.clone();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let _spawning = control
                .spawning
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let _child = control.child();
            let _ = locked_tx.send(());
            release_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .is_ok()
        });
        locked_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("lock holder acquired spawning and child locks");
        (release_tx, holder)
    }
}

#[cfg(test)]
impl Drop for HeldSpawn {
    fn drop(&mut self) {
        let mut active = self
            .0
            .spawning
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *active = false;
    }
}
