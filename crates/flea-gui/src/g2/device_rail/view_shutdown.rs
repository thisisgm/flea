//! Bounded window-quit and drop rollback for the unlock card: pending unmount-and-lock legs finish instead of stranding a LUKS container.
use super::super::process::{Event, Runner, Slot};
use super::super::unlock::{Card, Effect as CardEffect, Proc, Stage};
use super::UnlockView;
use gpui::{BackgroundExecutor, Context};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Bounded shutdown budget so post-Cancel unmount-and-lock rollback completes without wedging app quit.
const ROLLBACK_QUIT_BOUND: Duration = Duration::from_secs(5);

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

/// Owned rollback legs detached from `UnlockView` so `App::shutdown` or window close can poll them directly without a foreground task deadlock.
pub struct RollbackDrain {
    card: Card,
    handles: [Slot; 3],
    runner: Rc<dyn Runner>,
    epoch: Instant,
    executor: BackgroundExecutor,
}

impl RollbackDrain {
    pub async fn run(mut self) {
        let deadline = self.executor.now() + ROLLBACK_QUIT_BOUND;
        while let Some(proc) = active_proc(&self.handles) {
            let Some(events) = self.handles[proc as usize]
                .handle()
                .map(|h| h.events.clone())
            else {
                break;
            };
            let left = deadline.saturating_duration_since(self.executor.now());
            if left.is_zero() {
                break;
            }
            let next = futures_lite::future::or(async { Some(events.recv().await) }, async {
                self.executor.timer(left).await;
                None
            })
            .await;
            let Some(Ok(event)) = next else {
                break;
            };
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
        for slot in &mut self.handles {
            slot.kill();
        }
    }
}

impl UnlockView {
    /// Hands any pending unlock rollback to the caller so app quit or window close can drain unmount-and-lock legs within a bounded window.
    pub fn shutdown(&mut self, cx: &mut Context<Self>) -> Option<RollbackDrain> {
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
            executor: cx.background_executor().clone(),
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
