// Adaptive, progress-bounded gio trash chunking and bounded remote stat checks.
use super::{failure_reason, gio, list, uris_at, Entry, ItemIdentity, NewEntries, TRASH_CHUNK};
use flea::bytename::ExactText as _;
use std::io::ErrorKind;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

// Aim for ~4 s per gio chunk on slow mounts, well below TRASH_TIMEOUT (10 s).
const TARGET_CHUNK_MS: usize = 4_000;
const PROBE_DEADLINE: Duration = Duration::from_secs(3);

pub(crate) const UNKNOWN_REASON: &str =
    "The Trash took too long to answer; whether those items moved is unknown";
pub(crate) const CHANGED_REASON: &str =
    "those items changed while they were being moved, so they were left in place";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PathState {
    Gone,
    Present,
    Unknown,
}

// One lstat answer; the identity lets a retry tell the item it was given from a replacement at the same path.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Look {
    Gone,
    Present(ItemIdentity),
    Unknown,
}

impl Look {
    fn state(&self) -> PathState {
        match self {
            Look::Gone => PathState::Gone,
            Look::Present(_) => PathState::Present,
            Look::Unknown => PathState::Unknown,
        }
    }
}

pub(super) struct GioBatch {
    pub states: Vec<PathState>,
    // A retry was refused because its path no longer held the item the first call was given.
    pub changed: bool,
    pub stamps: Vec<String>,
    pub output: Option<std::process::Output>,
}

pub(super) fn is_timed_out(output: &Option<std::process::Output>) -> bool {
    matches!(
        output,
        Some(o) if matches!(o.status.code(), Some(124 | 137)) || o.status.signal() == Some(9)
    )
}

// Target chunk size from observed items/ms, clamped to [1, TRASH_CHUNK].
pub(super) fn next_chunk_size(items: usize, elapsed: Duration) -> usize {
    if items == 0 {
        return 1;
    }
    let ms = elapsed.as_millis() as usize;
    let per_item = ms / items;
    TARGET_CHUNK_MS
        .checked_div(per_item)
        .map_or(TRASH_CHUNK, |n| n.clamp(1, TRASH_CHUNK))
}

// Only ENOENT proves an item left its place; ENOTCONN, EIO or EACCES mean its state is unknown, never gone.
fn look(path: &Path) -> Look {
    match path.symlink_metadata() {
        Ok(meta) => Look::Present(ItemIdentity::record(&meta)),
        Err(error) if error.kind() == ErrorKind::NotFound => Look::Gone,
        Err(_) => Look::Unknown,
    }
}

#[cfg(test)]
pub(super) fn path_is_gone(path: &Path) -> bool {
    look(path).state() == PathState::Gone
}

// The limit is per answer, so many files on a slow server are all read and a silent one never wedges trash or trashland.
pub(super) fn look_all(paths: &[PathBuf], remote: bool) -> Vec<Look> {
    if !remote {
        return paths.iter().map(|p| look(p)).collect();
    }
    let owned = paths.to_vec();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for path in &owned {
            if tx.send(look(path)).is_err() {
                break;
            }
        }
    });
    gather(&rx, paths.len(), PROBE_DEADLINE)
}

pub(super) fn probe_states(paths: &[PathBuf], remote: bool) -> Vec<PathState> {
    look_all(paths, remote).iter().map(Look::state).collect()
}

// What answered before the first silence; the rest stays unknown.
fn gather(rx: &mpsc::Receiver<Look>, total: usize, silence: Duration) -> Vec<Look> {
    let mut looks = Vec::with_capacity(total);
    while looks.len() < total
        && let Ok(look) = rx.recv_timeout(silence)
    {
        looks.push(look);
    }
    looks.resize(total, Look::Unknown);
    looks
}

pub(crate) fn exists_bounded(path: &Path, remote: bool) -> bool {
    if !remote {
        return path.symlink_metadata().is_ok();
    }
    probe_states(&[path.to_path_buf()], true)
        .first()
        .is_some_and(|state| *state == PathState::Present)
}

pub(super) fn run(paths: &[&PathBuf], rest: &[usize]) -> GioBatch {
    let table = super::super::iomount::mount_table()
        .unwrap_or_else(|_| super::super::mountinfo::MountTable::empty());
    let mut mounts = super::super::mountinfo::ByParent::new(table);
    let any_remote = rest.iter().any(|&i| mounts.classify(paths[i]).1);
    run_with(
        paths,
        rest,
        any_remote,
        gio,
        look_all,
        super::super::hometrash::deletion_date_local,
    )
}

fn run_with<G, P, S>(
    paths: &[&PathBuf],
    rest: &[usize],
    any_remote: bool,
    mut run_gio: G,
    mut probe: P,
    mut now_stamp: S,
) -> GioBatch
where
    G: FnMut(&[&str]) -> Option<std::process::Output>,
    P: FnMut(&[PathBuf], bool) -> Vec<Look>,
    S: FnMut() -> String,
{
    let mut states = vec![PathState::Present; rest.len()];
    let mut stamps = vec![String::new(); rest.len()];
    // Each source as it was before its first gio call, so a retry never sends a replacement at the same path.
    let mut origins: Vec<Option<ItemIdentity>> = vec![None; rest.len()];
    // Set once a gio call left a position in place or unknown: the earliest call that may still have moved it.
    let mut sent_at: Vec<Option<String>> = vec![None; rest.len()];
    let mut changed = false;
    let mut output: Option<std::process::Output> = None;
    let mut pending: Vec<usize> = (0..rest.len()).collect();
    let mut chunk_size = if any_remote { 1 } else { TRASH_CHUNK };
    let at = |positions: &[usize]| -> Vec<PathBuf> {
        positions
            .iter()
            .map(|&pos| paths[rest[pos]].clone())
            .collect()
    };

    while !pending.is_empty() {
        let take = pending.len().min(chunk_size);
        let candidates: Vec<usize> = pending.drain(..take).collect();
        let mut chunk: Vec<usize> = Vec::with_capacity(take);
        for (&pos, seen) in candidates.iter().zip(probe(&at(&candidates), any_remote)) {
            let retried = sent_at[pos].is_some();
            match seen {
                // An earlier call moved it late: keep that call's time and do not send it again.
                Look::Gone if retried => {
                    states[pos] = PathState::Gone;
                    stamps[pos] = sent_at[pos].take().unwrap_or_default();
                    continue;
                }
                Look::Present(now) if retried => {
                    states[pos] = PathState::Present;
                    if !origins[pos].as_ref().is_some_and(|was| was.unedited(&now)) {
                        changed = true;
                        continue;
                    }
                    sent_at[pos] = None;
                }
                Look::Present(now) => origins[pos] = Some(now),
                Look::Gone | Look::Unknown => {}
            }
            chunk.push(pos);
        }
        if chunk.is_empty() {
            continue;
        }

        let chunk_paths = at(&chunk);
        let mut argv: Vec<String> = vec!["trash".to_string(), "--".to_string()];
        argv.extend(chunk_paths.iter().map(|p| p.exact_text().to_string()));
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        let stamp = now_stamp();
        let started = Instant::now();
        let out = run_gio(&refs);
        let elapsed = started.elapsed();
        let succeeded = matches!(&out, Some(o) if o.status.success());

        let mut moved_in_chunk = 0usize;
        let mut remaining_in_chunk = Vec::new();
        for (&pos, seen) in chunk.iter().zip(probe(&chunk_paths, any_remote)) {
            states[pos] = seen.state();
            // gio exits 0 only when this call moved every path it was given, so an earlier call's time no longer applies.
            let since = sent_at[pos].take().filter(|_| !succeeded);
            let since = since.unwrap_or_else(|| stamp.clone());
            if states[pos] == PathState::Gone {
                stamps[pos] = since;
                moved_in_chunk += 1;
            } else {
                sent_at[pos] = Some(since);
                remaining_in_chunk.push(pos);
            }
        }
        if succeeded {
            output = out;
            if any_remote {
                chunk_size = next_chunk_size(chunk.len(), elapsed);
            }
            continue;
        }
        // A chunk that timed out while moving items is a slow link, not a dead server: shrink and continue.
        if is_timed_out(&out) && moved_in_chunk > 0 {
            remaining_in_chunk.extend(pending);
            pending = remaining_in_chunk;
            chunk_size = next_chunk_size(moved_in_chunk, elapsed).min((moved_in_chunk / 2).max(1));
            continue;
        }
        // gio also exits non-zero over a path that had already left; with nothing left here, the rest still go.
        if remaining_in_chunk.is_empty() {
            continue;
        }
        output = out;
        break;
    }

    GioBatch {
        states,
        changed,
        stamps,
        output,
    }
}

// The one sentence a batch's failures share, so the early announce and the final result never word it differently.
fn trash_reason(
    failed: usize,
    gio_failed: bool,
    still_here: usize,
    output: &Option<std::process::Output>,
    moved: bool,
) -> String {
    if failed == 0 {
        String::new()
    } else if gio_failed {
        failure_reason(output, moved)
    } else if still_here > 0 {
        "those items are still there".to_string()
    } else {
        "those items are already gone".to_string()
    }
}

// gio's own complaint wins; without one, an unknown or changed item is named before the generic wording.
fn batch_reason(failed: usize, still_here: usize, batch: &GioBatch, moved: bool) -> String {
    let output = &batch.output;
    let succeeded = matches!(output, Some(o) if o.status.success());
    let complained = output.is_some() && !succeeded && !is_timed_out(output);
    if !complained && batch.states.contains(&PathState::Unknown) {
        UNKNOWN_REASON.to_string()
    } else if batch.changed && (output.is_none() || succeeded) {
        CHANGED_REASON.to_string()
    } else {
        trash_reason(
            failed,
            still_here > 0 && !succeeded,
            still_here,
            output,
            moved,
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finish(
    present: &[&PathBuf],
    mut entries: Vec<Option<Entry>>,
    mut rest: Vec<usize>,
    mut failed: usize,
    stop_reason: Option<String>,
    mut before: Option<Option<Vec<Entry>>>,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
    announce: &mut dyn FnMut(&[PathBuf], usize, &str),
) -> Result<(Vec<Entry>, usize, String), String> {
    if rest.is_empty() {
        let moved: Vec<PathBuf> = present
            .iter()
            .zip(&entries)
            .filter(|(_, entry)| entry.is_some())
            .map(|(path, _)| path.to_path_buf())
            .collect();
        let reason =
            stop_reason.unwrap_or_else(|| trash_reason(failed, false, 0, &None, !moved.is_empty()));
        announce(&moved, failed, &reason);
        super::super::hometrash::sync_folders(unsynced);
        return Ok((entries.into_iter().flatten().collect(), failed, reason));
    }
    super::super::hometrash::sync_folders(unsynced);
    rest.sort_unstable();
    let before = before.get_or_insert_with(list);
    let batch = run(present, &rest);
    let still_here = batch
        .states
        .iter()
        .filter(|s| **s != PathState::Gone)
        .count();
    failed += still_here;
    let moved: Vec<PathBuf> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.is_some())
        .map(|(i, _)| present[i].to_path_buf())
        .chain(
            rest.iter()
                .zip(&batch.states)
                .filter(|(_, state)| **state == PathState::Gone)
                .map(|(&i, _)| present[i].to_path_buf()),
        )
        .collect();
    let reason = if is_timed_out(&batch.output) || batch.states.contains(&PathState::Unknown) {
        batch_reason(failed, still_here, &batch, !moved.is_empty())
    } else {
        stop_reason.unwrap_or_else(|| batch_reason(failed, still_here, &batch, !moved.is_empty()))
    };
    announce(&moved, failed, &reason);
    let rest_moved = batch.states.contains(&PathState::Gone);
    let after = if rest_moved { list() } else { None };
    let listed = before
        .as_ref()
        .zip(after.as_ref())
        .map(|(b, a)| NewEntries::between(b, a));
    for (pos, i) in rest.into_iter().enumerate() {
        if batch.states[pos] != PathState::Gone {
            continue;
        }
        let p = present[i];
        entries[i] = Some(
            match listed.as_ref().and_then(|new| new.first(p)).cloned() {
                Some(e) => e,
                None => Entry::unresolved(
                    p.clone(),
                    uris_at(before.as_deref().unwrap_or_default(), p),
                    batch.stamps[pos].clone(),
                ),
            },
        );
    }
    Ok((entries.into_iter().flatten().collect(), failed, reason))
}

#[cfg(test)]
#[path = "trash_gio_tests.rs"]
mod tests;
