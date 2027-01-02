// Remote single-folder contents walk with shared per-mount worker permits and bounded deadline waits.
use super::seams::{stall_silence, test_pace};
use super::{Counted, Report};
use crate::backend::dirsize::{walk_core_expected, Progress, Tally};
use crate::backend::menu_actions::remote::acquire_worker;
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::PROGRESS_EVERY;
use crate::backend::trashmanifest::Cancellation;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CANCEL_POLL: Duration = Duration::from_millis(20);

// What the remote worker hands back: the walk's own tally, or the refusal before/after walk.
pub(super) struct RemoteDone {
    pub tally: Tally,
    pub cancelled: bool,
}

// The worker's lines to the menu thread: throttled progress, then the one ending.
pub(super) enum RemoteMsg {
    Report(Tally),
    Done(Result<RemoteDone, String>),
}

// The floor so far, the folder the walk is in and the stop all shared; the worker never touches the replies channel.
pub(super) struct RemoteShared {
    pub stop: AtomicBool,
    pub floor: Mutex<Tally>,
    pub at: Mutex<PathBuf>,
}

impl RemoteShared {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            stop: AtomicBool::new(false),
            floor: Mutex::new(Tally {
                bytes: 0,
                items: 0,
                partial: true,
                linked: false,
            }),
            at: Mutex::new(root),
        }
    }
}

// A remote walk runs beside the menu worker under the shared per-mount permit budget and bulk deadline.
pub(super) fn serve_remote(
    item: &Selected,
    cancel: &Cancellation,
    deadline: Duration,
    body: &str,
    mounts: &[PathBuf],
    report: Report<'_>,
) -> bool {
    let permit = match acquire_worker(mounts) {
        Ok(permit) => permit,
        Err(_) => {
            return report(Ok(Counted {
                tally: Tally {
                    bytes: 0,
                    items: 0,
                    partial: true,
                    linked: false,
                },
                done: true,
                cancelled: false,
            }));
        }
    };
    let shared = Arc::new(RemoteShared::new(item.path.clone()));
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let worker_item = item.clone();
    let worker_cancel = cancel.clone();
    let worker_shared = Arc::clone(&shared);
    let pace = test_pace();
    let mount_points: HashSet<PathBuf> = crate::backend::mountinfo::mounts_in(body)
        .into_iter()
        .map(|(mount, _)| mount)
        .filter(|mount| mount.starts_with(&item.path))
        .collect();
    std::thread::spawn(move || {
        // Hold the per-mount permit until this worker exits, even if the waiter returns early.
        let _permit = permit;
        remote_walk(
            &worker_item,
            &worker_cancel,
            &worker_shared,
            pace,
            &mount_points,
            &done_tx,
        );
    });
    let started = Instant::now();
    remote_wait_with(
        cancel,
        &shared,
        done_rx,
        deadline,
        || started.elapsed(),
        body,
        report,
    )
}

// The single syscall that decides the folder happens on the worker too, so a hung mount never holds the menu worker.
fn remote_walk(
    item: &Selected,
    cancel: &Cancellation,
    shared: &RemoteShared,
    pace: Option<Duration>,
    mount_points: &HashSet<PathBuf>,
    done: &Sender<RemoteMsg>,
) {
    let outcome = match item.current() {
        Ok(meta) if meta.is_dir() => {
            let stop = || {
                if let Some(pace) = pace {
                    std::thread::sleep(pace);
                }
                cancel.check().is_err() || shared.stop.load(Ordering::Relaxed)
            };
            let mut forwarded = Instant::now();
            let mut report = |tally: &Tally| {
                *shared
                    .floor
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = *tally;
                if forwarded.elapsed() >= PROGRESS_EVERY {
                    forwarded = Instant::now();
                    let _ = done.send(RemoteMsg::Report(*tally));
                }
            };
            let entering = |folder: &Path| {
                *shared
                    .at
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = folder.to_path_buf();
                if let Some(pace) = pace {
                    std::thread::sleep(pace);
                }
            };
            let dev_of = |entry: &Path| mount_points.contains(entry).then_some(u64::MAX);
            let tally = walk_core_expected(
                &item.path,
                item.expected_dev_ino(),
                &stop,
                Some(&dev_of),
                Some(Progress {
                    every: Duration::ZERO,
                    report: &mut report,
                    entering: Some(&entering),
                }),
            );
            let cancelled = cancel.check().is_err() || shared.stop.load(Ordering::Relaxed);
            if !cancelled && !tally.partial {
                match item.current() {
                    Ok(after) if after.is_dir() => Ok(RemoteDone { tally, cancelled }),
                    Ok(_) => Err("Selected item changed; reopen the menu.".into()),
                    Err(error) => Err(error),
                }
            } else {
                Ok(RemoteDone { tally, cancelled })
            }
        }
        Ok(_) => Err("Only a folder has contents to count.".into()),
        Err(error) => Err(error),
    };
    let _ = done.send(RemoteMsg::Done(outcome));
}

// Checks cancellation and deadline BEFORE waiting and BEFORE forwarding every message; emits exactly one terminal reply.
pub(super) fn remote_wait_with(
    cancel: &Cancellation,
    shared: &Arc<RemoteShared>,
    done: Receiver<RemoteMsg>,
    deadline: Duration,
    mut elapsed: impl FnMut() -> Duration,
    body: &str,
    report: Report<'_>,
) -> bool {
    let mut progress_due = Duration::ZERO;
    loop {
        if cancel.check().is_err() {
            return finish_cancelled(shared, None, report);
        }
        let now = elapsed();
        let remaining = deadline.saturating_sub(now);
        if remaining.is_zero() {
            return finish_expired(shared, done, body, report, None);
        }
        match done.recv_timeout(remaining.min(CANCEL_POLL)) {
            Ok(RemoteMsg::Report(tally)) => {
                if cancel.check().is_err() {
                    return finish_cancelled(shared, Some(tally), report);
                }
                let after = elapsed();
                if after >= deadline {
                    return finish_expired(shared, done, body, report, Some(tally));
                }
                if after >= progress_due {
                    progress_due = after.saturating_add(PROGRESS_EVERY);
                    if !report(Ok(Counted {
                        tally,
                        done: false,
                        cancelled: false,
                    })) {
                        shared.stop.store(true, Ordering::Relaxed);
                        return false;
                    }
                }
            }
            Ok(RemoteMsg::Done(outcome)) => {
                if cancel.check().is_err() {
                    let latest = outcome.as_ref().ok().map(|d| d.tally);
                    return finish_cancelled(shared, latest, report);
                }
                if elapsed() >= deadline {
                    let latest = outcome.as_ref().ok().map(|d| d.tally);
                    return finish_expired(shared, done, body, report, latest);
                }
                return report(outcome.map(|done| Counted {
                    tally: done.tally,
                    done: !done.cancelled,
                    cancelled: done.cancelled,
                }));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return report(Ok(Counted {
                    tally: timed_out_floor(shared),
                    done: true,
                    cancelled: false,
                }));
            }
        }
    }
}

fn finish_cancelled(shared: &Arc<RemoteShared>, latest: Option<Tally>, report: Report<'_>) -> bool {
    shared.stop.store(true, Ordering::Relaxed);
    report(Ok(Counted {
        tally: floor_with(shared, latest),
        done: false,
        cancelled: true,
    }))
}

fn finish_expired(
    shared: &Arc<RemoteShared>,
    done: Receiver<RemoteMsg>,
    body: &str,
    report: Report<'_>,
    latest: Option<Tally>,
) -> bool {
    shared.stop.store(true, Ordering::Relaxed);
    let tally = floor_with(shared, latest);
    if !body.is_empty() {
        let (watched, body, silence) = (Arc::clone(shared), body.to_string(), stall_silence());
        std::thread::spawn(move || watch_stall(&watched, &done, silence, &body));
    }
    report(Ok(Counted {
        tally,
        done: true,
        cancelled: false,
    }))
}

fn floor_with(shared: &RemoteShared, latest: Option<Tally>) -> Tally {
    let mut floor = timed_out_floor(shared);
    if let Some(tally) = latest {
        floor.bytes = floor.bytes.max(tally.bytes);
        floor.items = floor.items.max(tally.items);
        floor.linked |= tally.linked;
    }
    floor.partial = true;
    floor
}

// Past the deadline a walk silent for the single call bound is hung, so its folder's mount is marked; a walk that ends or counts again marks none.
fn watch_stall(shared: &RemoteShared, done: &Receiver<RemoteMsg>, silence: Duration, body: &str) {
    let (mut counted, mut moved) = (counted_of(shared), Instant::now());
    loop {
        match done.recv_timeout(CANCEL_POLL) {
            Ok(RemoteMsg::Done(_)) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(RemoteMsg::Report(_)) | Err(RecvTimeoutError::Timeout) => {}
        }
        let now = counted_of(shared);
        if now != counted {
            (counted, moved) = (now, Instant::now());
        }
        if moved.elapsed() >= silence {
            let at = shared
                .at
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            crate::backend::walkmounts::mark_holding(&at, body);
            return;
        }
    }
}

fn counted_of(shared: &RemoteShared) -> (u64, u64) {
    let floor = shared
        .floor
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    (floor.items, floor.bytes)
}

fn timed_out_floor(shared: &RemoteShared) -> Tally {
    let mut floor = *shared
        .floor
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    floor.partial = true;
    floor
}
