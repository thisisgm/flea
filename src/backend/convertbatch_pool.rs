// Bounded scoped-thread runner and CPU/memory concurrency caps for independent convert items.
use super::{progress, CONVERSION_PROGRESS, PROGRESS_TOTAL};
use crate::backend::{imageformats, opsreq::OpMsg, printconvert, printtool, sandbox};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::Sender,
    Mutex,
};

pub(super) const MAX_WORKERS: usize = 8;
const MAX_INPUT_EXTENSION_BYTES: usize = 10;
const BASE_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
const BYTES_PER_PIXEL: u64 = 16;
// One HEIC encode starts up to two threads per core, so three at a time fill the machine and more only add threads.
const HEIC_WORKERS: usize = 3;
// The threaded encoder peaked at about three times the single-thread estimate for a photo with transparency.
const HEIC_MEMORY_FACTOR: u64 = 3;
// Photos up to 4 megapixels finish far inside 30 CPU seconds, so enough of them to fill the pool run one thread each.
const HEIC_SMALL_BYTES: u64 = BASE_IMAGE_BYTES + 4_000_000 * BYTES_PER_PIXEL;
pub(super) const PDF_PAGE_BYTES: u64 = 256 * 1024 * 1024;

// Keep half of available memory free; one item always runs even on a tight box.
pub(super) fn worker_limit(avail_bytes: u64, per_item_bytes: u64, cores: usize) -> usize {
    ((avail_bytes / 2) / per_item_bytes.max(1)).clamp(1, cores.clamp(1, MAX_WORKERS) as u64)
        as usize
}

pub(super) fn image_bytes(path: &Path) -> u64 {
    let Some((header, Some(frames))) = imageformats::header_and_frames(path) else {
        return sandbox::ADDRESS_SPACE_BYTES;
    };
    if frames == 0 {
        return sandbox::ADDRESS_SPACE_BYTES;
    }
    let pixels = u64::from(header.width)
        .saturating_mul(u64::from(header.height))
        .saturating_mul(u64::from(frames));
    pixels
        .saturating_mul(BYTES_PER_PIXEL)
        .saturating_add(BASE_IMAGE_BYTES)
        .min(sandbox::ADDRESS_SPACE_BYTES)
}

fn parse_meminfo_available(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let kib = line
            .strip_prefix("MemAvailable:")?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
        Some(kib.saturating_mul(1024))
    })
}

fn cgroup_available_bytes(cgroup_text: &str, root: &Path) -> Option<u64> {
    let rel = cgroup_text
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?
        .trim_start_matches('/');
    let mut dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let mut min_avail: Option<u64> = None;
    loop {
        if let Ok(max_text) = std::fs::read_to_string(dir.join("memory.max"))
            && let Ok(max) = max_text.trim().parse::<u64>()
        {
            let current = std::fs::read_to_string(dir.join("memory.current"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let avail = max.saturating_sub(current);
            min_avail = Some(min_avail.map_or(avail, |prev| prev.min(avail)));
        }
        if dir == root || !dir.pop() {
            break;
        }
    }
    min_avail
}

fn available_memory_bytes() -> u64 {
    let host = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| parse_meminfo_available(&t))
        .unwrap_or(0);
    let cgroup = std::fs::read_to_string("/proc/self/cgroup")
        .ok()
        .and_then(|t| cgroup_available_bytes(&t, Path::new("/sys/fs/cgroup")));
    match cgroup {
        Some(limit) if host > 0 => host.min(limit),
        Some(limit) => limit,
        None => host,
    }
}

fn available_cores() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

pub(super) fn workers_for(count: usize, per_item_bytes: u64) -> usize {
    if count <= 1 {
        return 1;
    }
    worker_limit(available_memory_bytes(), per_item_bytes, available_cores()).min(count)
}

// How many pictures convert at once, and the threads each may start.
pub(super) fn image_slots(format: &str, count: usize, per_item_bytes: u64) -> (usize, printtool::Threads) {
    let small_batch = count > 1 && count >= available_cores().min(MAX_WORKERS) && per_item_bytes <= HEIC_SMALL_BYTES;
    if format == "heic" && !small_batch {
        let workers = workers_for(count.min(HEIC_WORKERS), per_item_bytes.saturating_mul(HEIC_MEMORY_FACTOR));
        return (workers, printtool::Threads::HeicEncoder);
    }
    let workers = workers_for(count, per_item_bytes);
    (workers, printtool::Threads::beside(workers))
}

pub(super) fn stage_one(n: usize, path: &Path, work_dir: &Path, stop: &dyn Fn() -> bool) -> Result<PathBuf, String> {
    let ext = printconvert::extension(path);
    let ext = if ext.len() <= MAX_INPUT_EXTENSION_BYTES
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        ext.as_str()
    } else {
        "image"
    };
    let staged = work_dir.join(format!("input-{n}.{ext}"));
    printtool::stage(path, &staged, stop)?;
    Ok(staged)
}

pub(super) fn stage_many(
    paths: &[PathBuf],
    work_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(Vec<PathBuf>, u64), String> {
    let workers = available_cores().clamp(1, MAX_WORKERS).min(paths.len());
    let staged = run_all(paths.len(), workers, cancel, |n, stop| {
        if stop() {
            return Err("cancelled".into());
        }
        let path = stage_one(n, &paths[n], work_dir, stop)?;
        let estimate = image_bytes(&path);
        Ok((path, estimate))
    })?;
    let peak = staged.iter().map(|(_, bytes)| *bytes).max().unwrap_or(0);
    Ok((staged.into_iter().map(|(path, _)| path).collect(), peak))
}

pub(super) struct Progress<'a> {
    tx: &'a Sender<OpMsg>,
    id: usize,
    request_id: usize,
    total: usize,
    done: Mutex<usize>,
}

impl<'a> Progress<'a> {
    pub(super) fn new(tx: &'a Sender<OpMsg>, id: usize, request_id: usize, total: usize) -> Self {
        Self {
            tx,
            id,
            request_id,
            total: total.max(1),
            done: Mutex::new(0),
        }
    }

    pub(super) fn start(&self, path: &Path) {
        let _guard = self.done.lock().unwrap_or_else(|e| e.into_inner());
        progress(
            self.tx,
            "convert",
            self.id,
            self.request_id,
            0,
            PROGRESS_TOTAL,
            path,
        );
    }

    pub(super) fn step(&self, path: &Path) {
        let mut done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        *done = (*done + 1).min(self.total);
        progress(
            self.tx,
            "convert",
            self.id,
            self.request_id,
            *done * CONVERSION_PROGRESS / self.total,
            PROGRESS_TOTAL,
            path,
        );
    }
}

pub(super) fn run_all<T, F>(
    count: usize,
    workers: usize,
    cancel: &AtomicBool,
    run_one: F,
) -> Result<Vec<T>, String>
where
    T: Send,
    F: Fn(usize, &dyn Fn() -> bool) -> Result<T, String> + Sync,
{
    if count == 0 {
        return Ok(Vec::new());
    }
    let workers = workers.clamp(1, MAX_WORKERS).min(count);
    if workers == 1 {
        let stop = || cancel.load(Ordering::Relaxed);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            if stop() {
                return Err("cancelled".into());
            }
            out.push(run_one(i, &stop)?);
        }
        return Ok(out);
    }
    let next = AtomicUsize::new(0);
    let fail_at = AtomicUsize::new(usize::MAX);
    let slots: Mutex<Vec<Option<Result<T, String>>>> =
        Mutex::new((0..count).map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= count || i >= fail_at.load(Ordering::Relaxed) {
                    break;
                }
                let stop = || cancel.load(Ordering::Relaxed) || fail_at.load(Ordering::Relaxed) < i;
                let outcome = run_one(i, &stop);
                if outcome.is_err() && !cancel.load(Ordering::Relaxed) {
                    fail_at.fetch_min(i, Ordering::Relaxed);
                }
                slots.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(outcome);
            });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let mut out = Vec::with_capacity(count);
    for slot in slots.into_inner().unwrap_or_else(|e| e.into_inner()) {
        match slot {
            Some(Ok(item)) => out.push(item),
            Some(Err(err)) => return Err(err),
            None => return Err("cancelled".into()),
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "convertbatch_pool_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "convertbatch_pool_r3_tests.rs"]
mod r3_tests;
