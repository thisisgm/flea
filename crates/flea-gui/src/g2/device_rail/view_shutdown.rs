//! Bounded window-close and app-quit rollback for the unlock card: pending unmount-and-lock legs finish instead of stranding a LUKS container.
use super::super::process::{Event, Runner, Slot, KILL_RETRY_BOUND, KILL_RETRY_SLICE};
use super::super::unlock::{Card, Effect as CardEffect, Proc, Stage};
use super::UnlockView;
use crate::navigation::folder_state::PendingWrites;
use async_io::Timer;
use futures_lite::future;
use gpui::{App, Global, Task};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Bounded shutdown budget so post-Cancel unmount-and-lock rollback completes without wedging app quit.
const ROLLBACK_QUIT_BOUND: Duration = Duration::from_secs(5);
/// Short wakeup slice during synchronous quit so a cancelled foreground reader cannot starve recv().
const ROLLBACK_POLL_SLICE: Duration = Duration::from_millis(10);

struct ActiveRollback {
    drain: Option<RollbackDrain>,
    task: Option<Task<()>>,
}

type SharedDrain = Rc<RefCell<ActiveRollback>>;

thread_local! {
    static ACTIVE_ROLLBACKS: RefCell<Vec<SharedDrain>> = const { RefCell::new(Vec::new()) };
}

struct RollbackQuitHook;
impl Global for RollbackQuitHook {}

fn active_proc(handles: &[Slot; 3]) -> Option<Proc> {
    [Proc::Lock, Proc::Mount, Proc::Unlock]
        .into_iter()
        .find(|proc| handles[*proc as usize].handle().is_some())
}

fn apply_rollback_effects(
    handles: &mut [Slot; 3],
    runner: &Rc<dyn Runner>,
    effects: Vec<CardEffect>,
) {
    for effect in effects {
        match effect {
            CardEffect::Start(proc, job) => {
                let handle = runner.start(job);
                handles[proc as usize].start(handle);
            }
            CardEffect::Kill(proc) => {
                if let Some(handle) = handles[proc as usize].handle() {
                    handle.kill();
                }
            }
            CardEffect::WithholdInput(proc) => {
                if let Some(handle) = handles[proc as usize].handle() {
                    handle.withhold_input();
                }
            }
            CardEffect::Closed | CardEffect::Unlocked { .. } | CardEffect::LockFailed(_) => {}
        }
    }
}

fn register_rollback(drain: RollbackDrain) -> SharedDrain {
    let shared = Rc::new(RefCell::new(ActiveRollback {
        drain: Some(drain),
        task: None,
    }));
    ACTIVE_ROLLBACKS.with(|list| {
        let mut list = list.borrow_mut();
        list.retain(|entry| entry.borrow().drain.is_some());
        list.push(shared.clone());
    });
    shared
}

fn prune_rollbacks() {
    ACTIVE_ROLLBACKS.with(|list| {
        list.borrow_mut()
            .retain(|entry| entry.borrow().drain.is_some());
    });
}

fn ensure_quit_hook(cx: &mut App) {
    if !cx.has_global::<RollbackQuitHook>() {
        cx.set_global(RollbackQuitHook);
        cx.on_app_quit(|_| {
            teardown_rollbacks();
            async {}
        })
        .detach();
    }
}

async fn drive_async(shared: SharedDrain) {
    loop {
        let next_wait = {
            let guard = shared.borrow();
            let Some(drain) = guard.drain.as_ref() else {
                return;
            };
            let Some(proc) = active_proc(&drain.handles) else {
                break;
            };
            let Some(events) = drain.handles[proc as usize]
                .handle()
                .map(|h| h.events.clone())
            else {
                break;
            };
            (proc, events, drain.deadline)
        };
        let (proc, events, deadline) = next_wait;
        if Instant::now() >= deadline {
            break;
        }
        let next = future::or(async { Some(events.recv().await) }, async {
            Timer::at(deadline).await;
            None
        })
        .await;
        let Some(Ok(event)) = next else {
            break;
        };
        let mut guard = shared.borrow_mut();
        let Some(drain) = guard.drain.as_mut() else {
            return;
        };
        drain.advance(proc, event);
    }
    let mut guard = shared.borrow_mut();
    let expired = guard.drain.take();
    guard.task = None;
    drop(guard);
    drop(expired);
    prune_rollbacks();
}

struct ExpiringSlots {
    slots: Vec<Slot>,
    retry_until: Instant,
}

impl ExpiringSlots {
    fn poll(&mut self) -> bool {
        self.slots.retain_mut(|slot| !slot.try_kill_nonblocking());
        self.slots.is_empty()
    }
}

impl Drop for ExpiringSlots {
    fn drop(&mut self) {
        self.slots.iter_mut().for_each(Slot::kill);
    }
}

fn take_registered_rollbacks() -> Vec<RollbackDrain> {
    let entries = ACTIVE_ROLLBACKS.with(|list| std::mem::take(&mut *list.borrow_mut()));
    let mut drains = Vec::with_capacity(entries.len());
    for entry in entries {
        // Cancel each async foreground task first so it unregisters its channel waiter before blocking drain starts.
        let task = entry.borrow_mut().task.take();
        drop(task);
        if let Some(drain) = entry.borrow_mut().drain.take() {
            drains.push(drain);
        }
    }
    drains
}

/// Synchronously drains every active unlock rollback within its 5 s bound, independent of GPUI's 200 ms quit timeout.
pub fn teardown_rollbacks() {
    teardown_rollbacks_with_writes(None, None, Vec::new());
}

/// Synchronously drains registered rollbacks, an optional direct quit drain, pending state writes, and unsettled rail slots.
pub(crate) fn teardown_rollbacks_with_writes(
    extra: Option<RollbackDrain>,
    writes: Option<PendingWrites>,
    rail_slots: Vec<Slot>,
) {
    let mut drains = take_registered_rollbacks();
    if let Some(drain) = extra {
        drains.push(drain);
    }
    if !drains.is_empty() || writes.is_some() || !rail_slots.is_empty() {
        let _ = RollbackDrain::drain_batch_blocking(drains, writes, rail_slots, false);
    }
}

/// Waits for pending closing state writes up to their shared deadline.
#[cfg(test)]
pub(crate) fn wait_writes_blocking(writes: PendingWrites) {
    let _ = RollbackDrain::drain_batch_blocking(Vec::new(), Some(writes), Vec::new(), false);
}

/// Waits for closing state writes on interactive close while cooperatively servicing registered rollbacks.
pub(crate) fn wait_writes_interactive(writes: PendingWrites, cx: &mut App) {
    let drains = take_registered_rollbacks();
    let remaining = RollbackDrain::drain_batch_blocking(drains, Some(writes), Vec::new(), true);
    for drain in remaining {
        drain.schedule(cx);
    }
}

/// Single rollback owner surviving both non-last window close and app quit past GPUI's 200 ms quit timeout.
pub struct RollbackDrain {
    card: Card,
    handles: [Slot; 3],
    runner: Rc<dyn Runner>,
    epoch: Instant,
    deadline: Instant,
}

impl RollbackDrain {
    fn advance(&mut self, proc: Proc, event: Event) {
        let ms = self.epoch.elapsed().as_millis() as u64;
        let effects = match event {
            Event::Started => self.card.started(proc),
            Event::Exited(outcome) => {
                self.handles[proc as usize] = Slot::default();
                self.card.exited(proc, &outcome, ms)
            }
        };
        apply_rollback_effects(&mut self.handles, &self.runner, effects);
    }

    /// Runs asynchronously while another window may remain open, staying registered so app quit finishes it synchronously if needed.
    pub fn schedule(self, cx: &mut App) {
        let shared = register_rollback(self);
        ensure_quit_hook(cx);
        let task_shared = shared.clone();
        let task = cx.spawn(async move |_| drive_async(task_shared).await);
        shared.borrow_mut().task = Some(task);
    }

    /// Drains active rollback legs, expiring shutdown kill retries, and pending state writes in one shared loop.
    fn drain_batch_blocking(
        mut drains: Vec<Self>,
        mut writes: Option<PendingWrites>,
        rail_slots: Vec<Slot>,
        stop_on_writes_done: bool,
    ) -> Vec<Self> {
        let mut expiring: Vec<ExpiringSlots> = (!rail_slots.is_empty())
            .then(|| ExpiringSlots {
                slots: rail_slots,
                retry_until: Instant::now() + KILL_RETRY_BOUND,
            })
            .into_iter()
            .collect();
        loop {
            let now = Instant::now();
            let writes_pending = writes.as_mut().is_some_and(|pending| pending.poll(now));
            if !writes_pending {
                writes = None;
            }

            let mut idx = 0;
            while idx < drains.len() {
                let mut closed = false;
                while let Some(proc) = active_proc(&drains[idx].handles) {
                    let Some(events) = drains[idx].handles[proc as usize]
                        .handle()
                        .map(|h| h.events.clone())
                    else {
                        break;
                    };
                    match events.try_recv() {
                        Ok(event) => drains[idx].advance(proc, event),
                        Err(async_channel::TryRecvError::Empty) => break,
                        Err(async_channel::TryRecvError::Closed) => {
                            closed = true;
                            break;
                        }
                    }
                }
                if active_proc(&drains[idx].handles).is_none() {
                    drains.swap_remove(idx);
                    continue;
                }
                let now = Instant::now();
                if closed || now >= drains[idx].deadline {
                    let mut expired = drains.swap_remove(idx);
                    if !stop_on_writes_done {
                        let slots: Vec<Slot> = std::mem::take(&mut expired.handles)
                            .into_iter()
                            .filter(|slot| slot.handle().is_some())
                            .collect();
                        if !slots.is_empty() {
                            expiring.push(ExpiringSlots {
                                slots,
                                retry_until: now + KILL_RETRY_BOUND,
                            });
                        }
                    }
                    continue;
                }
                idx += 1;
            }

            let mut eidx = 0;
            while eidx < expiring.len() {
                let now = Instant::now();
                if expiring[eidx].poll() || now >= expiring[eidx].retry_until {
                    expiring.swap_remove(eidx);
                } else {
                    eidx += 1;
                }
            }

            if stop_on_writes_done {
                if !writes_pending {
                    return drains;
                }
            } else if drains.is_empty() && expiring.is_empty() && !writes_pending {
                return drains;
            }

            let now = Instant::now();
            let earliest = drains
                .iter()
                .map(|drain| drain.deadline.saturating_duration_since(now))
                .chain(
                    expiring
                        .iter()
                        .map(|entry| entry.retry_until.saturating_duration_since(now)),
                )
                .chain(
                    writes
                        .as_ref()
                        .and_then(PendingWrites::deadline)
                        .map(|deadline| deadline.saturating_duration_since(now)),
                )
                .min()
                .unwrap_or(Duration::ZERO);
            if earliest.is_zero() {
                continue;
            }
            let slice = if expiring.is_empty() {
                ROLLBACK_POLL_SLICE
            } else {
                KILL_RETRY_SLICE
            };
            future::block_on(Timer::after(earliest.min(slice)));
        }
    }
}

impl Drop for RollbackDrain {
    fn drop(&mut self) {
        self.handles.iter_mut().for_each(Slot::kill);
    }
}

impl UnlockView {
    /// Hands any pending unlock rollback to the caller so window close or app quit can finish unmount-and-lock cleanly.
    pub fn shutdown(&mut self) -> Option<RollbackDrain> {
        self.name_job.kill();
        self._timer = None;
        self._readers.clear();
        let mut card = self.host.card.take()?;
        if card.opened || matches!(card.stage(), Stage::Unlock | Stage::Mount) {
            let effects = card.close();
            apply_rollback_effects(&mut self.handles, &self.runner, effects);
        }
        active_proc(&self.handles)?;
        Some(RollbackDrain {
            card,
            handles: std::mem::take(&mut self.handles),
            runner: self.runner.clone(),
            epoch: self.epoch,
            deadline: Instant::now() + ROLLBACK_QUIT_BOUND,
        })
    }
}

impl Drop for UnlockView {
    fn drop(&mut self) {
        self.name_job.kill();
        let card = self.host.card.as_ref();
        if !card.is_some_and(Card::rolling_back_mount) {
            self.handles[Proc::Mount as usize].kill();
        }
        if card.is_none_or(|c| !c.started_unlock()) {
            if let Some(handle) = self.handles[Proc::Unlock as usize].handle() {
                handle.withhold_input();
            }
            self.handles[Proc::Unlock as usize].kill();
        }
    }
}
