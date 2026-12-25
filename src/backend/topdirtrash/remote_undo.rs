// Bounded concurrent Undo for batches of independent remote topdir Trash entries (sshfs, nfs, nfs4).
use super::sshfs::{
    is_in_flight, is_transport_error, run_bounded, transport_message, DRAIN_DEADLINE,
    SETUP_DEADLINE, SSHFS_WORKERS, STALL_DEADLINE,
};
use super::sshfs_restore::{
    lexical_inside_mount, restore_in, RestoreError, RestoreSignals, TargetTrash, RESTORE_TIMED_OUT,
    VERIFY_FAILED,
};
use super::{destdir, locations, mount_body, mountinfo, records};
use crate::backend::undo::Step;
use crate::error::FleaError;
use std::collections::{BTreeMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

struct PlanItem {
    mount: PathBuf,
    uri_path: PathBuf,
    name: OsString,
    target: PathBuf,
}

fn undo_err(msg: String) -> FleaError {
    FleaError {
        where_: "undo".to_string(),
        path: String::new(),
        msg,
    }
}

fn partial_msg(base: String, restored: usize, total: usize, unknown: bool) -> String {
    if restored == 0 {
        return if unknown {
            format!("{base}; whether any item was restored is unknown")
        } else {
            base
        };
    }
    let noun = if restored == 1 {
        "item was"
    } else {
        "items were"
    };
    if unknown {
        format!("{base}; {restored} {noun} restored, whether the rest were restored is unknown")
    } else {
        format!(
            "{base}; {restored} {noun} restored, {} left in the Trash",
            total.saturating_sub(restored)
        )
    }
}

// What the workers of one mount answered so far.
#[derive(Default)]
struct Tally {
    done: usize,
    restored: usize,
    first_err: Option<String>,
    any_unknown: bool,
}

impl Tally {
    // Counts one answer; true when it is the first failure. A later failure still says whether its item is unknown.
    fn take(&mut self, outcome: Result<(), RestoreError>) -> bool {
        self.done += 1;
        let Err(error) = outcome else {
            self.restored += 1;
            return false;
        };
        self.any_unknown |= error.unknown;
        let first = self.first_err.is_none();
        self.first_err.get_or_insert(error.msg);
        first
    }

    // The one sentence a stopped batch answers: what stopped it, then what is known about the items.
    fn stopped_msg(self, prior: usize, total: usize, timed_out: bool, any_started: bool) -> String {
        let restored = prior + self.restored;
        let base = self.first_err.unwrap_or_else(|| RESTORE_TIMED_OUT.into());
        let unknown = self.any_unknown || (timed_out && (restored > 0 || any_started));
        partial_msg(base, restored, total, unknown)
    }
}

// Returns None when the batch cannot run concurrently (single item, non-remote, held, or nested/duplicate paths).
pub(crate) fn try_restore_remote_batch(steps: &[Step]) -> Option<Result<(), FleaError>> {
    if steps.len() <= 1 {
        return None;
    }
    let mounts = mountinfo::topdir_mounts_in(&mount_body());
    let mut plan = Vec::with_capacity(steps.len());
    let (mut seen_targets, mut seen_uris) = (
        HashSet::with_capacity(steps.len()),
        HashSet::with_capacity(steps.len()),
    );
    for step in steps.iter().rev() {
        let Step::Trashed(entry) = step else {
            return None;
        };
        if entry.folder.is_some() || destdir::is_held(&entry.original) {
            return None;
        }
        let raw = entry.uri.strip_prefix(records::PREFIX)?;
        let uri_path = PathBuf::from(OsString::from_vec(crate::paths::percent_decode_bytes(raw)));
        if uri_path
            .components()
            .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
        {
            return None;
        }
        let (mount, _, kind) = mountinfo::deepest_topdir(&uri_path, &mounts)?;
        if *kind != mountinfo::TopdirKind::Remote {
            return None;
        }
        let name = uri_path.file_name().map(OsStr::to_os_string)?;
        let target = destdir::spelled(&entry.original).into_owned();
        if !lexical_inside_mount(mount, &target)
            || !seen_targets.insert(target.clone())
            || !seen_uris.insert(entry.uri.clone())
        {
            return None;
        }
        plan.push(PlanItem {
            mount: mount.clone(),
            uri_path,
            name,
            target,
        });
    }
    // Nested targets (a folder and its own child) must run sequentially in reverse order.
    let mut sorted: Vec<&Path> = plan.iter().map(|item| item.target.as_path()).collect();
    sorted.sort_unstable();
    if sorted.windows(2).any(|pair| pair[1].starts_with(pair[0])) {
        return None;
    }
    if plan.iter().any(|item| is_in_flight(&item.target)) {
        return Some(Err(undo_err(
            "an item at that path is still moving to the Trash".into(),
        )));
    }
    Some(run_plan(plan))
}

fn run_plan(plan: Vec<PlanItem>) -> Result<(), FleaError> {
    let total = plan.len();
    let mut by_mount: BTreeMap<PathBuf, Vec<PlanItem>> = BTreeMap::new();
    for item in plan {
        by_mount.entry(item.mount.clone()).or_default().push(item);
    }
    let mut restored_so_far = 0usize;
    for (mount, items) in by_mount {
        let top = mount.clone();
        // One item for each Trash root named here; a root that is gone or not private fails its own items below.
        let mut named: Vec<PathBuf> = items.iter().map(|item| item.uri_path.clone()).collect();
        named.sort_unstable();
        named.dedup_by(|a, b| a.parent() == b.parent());
        let setup = run_bounded(SETUP_DEADLINE, move |answered| {
            named
                .iter()
                .filter_map(|uri| locations::open_for_uri(&top, uri, answered).transpose())
                .collect::<std::io::Result<Vec<_>>>()
        });
        let locs = match setup {
            Some(Ok(locs)) => locs,
            Some(Err(e)) if is_transport_error(&e) => {
                let msg = partial_msg(transport_message(&e, false), restored_so_far, total, false);
                return Err(undo_err(msg));
            }
            Some(Err(_)) => {
                return Err(undo_err(partial_msg(
                    VERIFY_FAILED.into(),
                    restored_so_far,
                    total,
                    false,
                )));
            }
            None => {
                return Err(undo_err(partial_msg(
                    RESTORE_TIMED_OUT.into(),
                    restored_so_far,
                    total,
                    false,
                )));
            }
        };
        restored_so_far += run_mount_batch(Arc::new(locs), items, restored_so_far, total)?;
    }
    Ok(())
}

fn run_mount_batch(
    locs: Arc<Vec<locations::Location>>,
    items: Vec<PlanItem>,
    prior: usize,
    total_batch: usize,
) -> Result<usize, FleaError> {
    let total = items.len();
    let (items, next, stop, any_started) = (
        Arc::new(items),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (tx, rx) = mpsc::channel::<Option<Result<(), RestoreError>>>();
    let mut handles = Vec::with_capacity(total.min(SSHFS_WORKERS));
    for _ in 0..total.min(SSHFS_WORKERS) {
        let (locs, items, next, stop, any_started, tx) = (
            Arc::clone(&locs),
            Arc::clone(&items),
            Arc::clone(&next),
            Arc::clone(&stop),
            Arc::clone(&any_started),
            tx.clone(),
        );
        handles.push(std::thread::spawn(move || {
            let ping_tx = Mutex::new(tx.clone());
            let answered = || {
                if let Ok(g) = ping_tx.lock() {
                    let _ = g.send(None);
                }
            };
            while !stop.load(Ordering::Acquire) {
                let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    break;
                };
                let loc = locs
                    .iter()
                    .find(|l| item.uri_path.parent() == Some(l.root.join("files").as_path()));
                let outcome = match loc {
                    Some(loc) => {
                        let signals = RestoreSignals {
                            answered: &answered,
                            cancelled: &stop,
                            rename_started: &any_started,
                        };
                        restore_in(
                            TargetTrash::Ready(loc),
                            &item.name,
                            &item.target,
                            &signals,
                            || {},
                        )
                    }
                    None => Err(VERIFY_FAILED.into()),
                };
                let failed = outcome.is_err();
                if failed {
                    stop.store(true, Ordering::Release);
                }
                if tx.send(Some(outcome)).is_err() || failed {
                    break;
                }
            }
        }));
    }
    drop(tx);
    let (mut tally, mut timed_out) = (Tally::default(), false);
    let mut last_progress = Instant::now();
    while tally.done < total {
        let deadline = if tally.first_err.is_some() {
            DRAIN_DEADLINE
        } else {
            STALL_DEADLINE
        };
        let wait = deadline.saturating_sub(last_progress.elapsed());
        if wait.is_zero() {
            stop.store(true, Ordering::Release);
            timed_out = true;
            break;
        }
        match rx.recv_timeout(wait) {
            Ok(None) if tally.first_err.is_none() => last_progress = Instant::now(),
            Ok(None) => {}
            Ok(Some(res)) => {
                if tally.first_err.is_none() {
                    last_progress = Instant::now();
                }
                if tally.take(res) {
                    stop.store(true, Ordering::Release);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::Release);
                timed_out = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if timed_out {
        std::thread::spawn(move || {
            handles.into_iter().for_each(|h| {
                let _ = h.join();
            })
        });
    } else {
        handles.into_iter().for_each(|h| {
            let _ = h.join();
        });
    }
    if timed_out || tally.first_err.is_some() {
        return Err(undo_err(tally.stopped_msg(
            prior,
            total_batch,
            timed_out,
            any_started.load(Ordering::Acquire),
        )));
    }
    Ok(tally.restored)
}

#[cfg(test)]
#[path = "remote_undo_tests.rs"]
mod tests;
