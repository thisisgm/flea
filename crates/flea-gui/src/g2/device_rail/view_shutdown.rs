//! Bounded window-close and app-quit rollback for the unlock card: pending unmount-and-lock legs finish instead of stranding a LUKS container.
use super::super::process::{Event, Runner, Slot};
use super::super::unlock::{Card, Effect as CardEffect, Proc, Stage};
use super::UnlockView;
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
    guard.drain = None;
    guard.task = None;
    drop(guard);
    prune_rollbacks();
}

/// Synchronously drains every active unlock rollback within its 5 s bound, independent of GPUI's 200 ms quit timeout.
pub fn teardown_rollbacks() {
    let entries = ACTIVE_ROLLBACKS.with(|list| std::mem::take(&mut *list.borrow_mut()));
    for entry in entries {
        // Cancel the async foreground task first so it unregisters its channel waiter before blocking drain starts.
        let task = entry.borrow_mut().task.take();
        drop(task);
        let drain = entry.borrow_mut().drain.take();
        if let Some(drain) = drain {
            drain.run_blocking();
        }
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

    /// Drains pending unmount-and-lock legs synchronously up to the 5 s rollback bound.
    pub fn run_blocking(mut self) {
        while let Some(proc) = active_proc(&self.handles) {
            let Some(events) = self.handles[proc as usize]
                .handle()
                .map(|h| h.events.clone())
            else {
                break;
            };
            match events.try_recv() {
                Ok(event) => {
                    self.advance(proc, event);
                    continue;
                }
                Err(async_channel::TryRecvError::Closed) => break,
                Err(async_channel::TryRecvError::Empty) => {}
            }
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let wait = left.min(ROLLBACK_POLL_SLICE);
            let next = future::block_on(future::or(async { Some(events.recv().await) }, async {
                Timer::after(wait).await;
                None
            }));
            match next {
                Some(Ok(event)) => self.advance(proc, event),
                Some(Err(_)) => break,
                None => {}
            }
        }
    }
}

impl Drop for RollbackDrain {
    fn drop(&mut self) {
        for slot in &mut self.handles {
            slot.kill_for_shutdown();
        }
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
