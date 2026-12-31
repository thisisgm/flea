//! Off-UI AirDrop run reaping and grace-escalation fallback when thread spawning fails.
use super::{force_kill, gone, Held, REAP};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

fn escalate_if_overdue(runs: &[Held], kill_at: Instant, killed: &mut bool) {
    if !*killed && Instant::now() >= kill_at {
        *killed = true;
        for run in runs {
            if !gone(run) {
                force_kill(run);
            }
        }
    }
}

fn reap_runs_blocking<T>(runs: Vec<Held>, grace: Duration, leave: impl FnOnce() -> T) {
    let held = leave();
    let kill_at = Instant::now() + grace;
    let mut killed = false;
    while !runs.iter().all(gone) {
        escalate_if_overdue(&runs, kill_at, &mut killed);
        std::thread::sleep(REAP);
    }
    drop(held);
}

fn spawn_reap_thread(
    #[cfg(test)] fail_spawn: Option<&Arc<std::sync::atomic::AtomicBool>>,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(flag) = fail_spawn {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        return Err(std::io::Error::other(
            "injected reaper thread spawn failure",
        ));
    }
    std::thread::Builder::new()
        .name("flea-airdrop-reap".into())
        .spawn(work)
        .map(|_| ())
}

/// Runs the reaper on a fresh thread, retaining `runs` and `leave` across spawn failure and falling back to `executor`.
pub(super) fn dispatch<T: Send + 'static>(
    runs: Vec<Held>,
    grace: Duration,
    executor: Option<gpui::BackgroundExecutor>,
    leave: impl FnOnce() -> T + Send + 'static,
    #[cfg(test)] fail_spawn: Option<Arc<std::sync::atomic::AtomicBool>>,
) {
    let state = Arc::new(Mutex::new(Some((runs, leave))));
    let worker_state = state.clone();
    let spawned = spawn_reap_thread(
        #[cfg(test)]
        fail_spawn.as_ref(),
        move || {
            let Some((runs, leave)) = worker_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            else {
                return;
            };
            reap_runs_blocking(runs, grace, leave);
        },
    );
    if let Err(error) = spawned {
        eprintln!("flea: AirDrop could not spawn reaper thread: {error}");
        let Some((runs, leave)) = state.lock().unwrap_or_else(PoisonError::into_inner).take()
        else {
            return;
        };
        if let Some(executor) = executor {
            let timer_exec = executor.clone();
            executor
                .spawn(async move {
                    let held = leave();
                    let kill_at = Instant::now() + grace;
                    let mut killed = false;
                    while !runs.iter().all(gone) {
                        escalate_if_overdue(&runs, kill_at, &mut killed);
                        timer_exec.timer(REAP).await;
                    }
                    drop(held);
                })
                .detach();
        } else {
            reap_runs_blocking(runs, grace, leave);
        }
    }
}
