//! Dedicated bounded OS-thread directory peeks so a stalled GVFS mount never blocks GPUI's background executor.
use std::sync::atomic::{AtomicUsize, Ordering};

/// Cap concurrent OS peek threads so repeated stalled GVFS mounts cannot leak unbounded threads.
const MAX_PEEK_THREADS: usize = 4;

static PEEK_THREADS: AtomicUsize = AtomicUsize::new(0);

struct PeekPermit;

impl Drop for PeekPermit {
    fn drop(&mut self) {
        PEEK_THREADS.fetch_sub(1, Ordering::AcqRel);
    }
}

fn acquire_permit() -> Option<PeekPermit> {
    let mut active = PEEK_THREADS.load(Ordering::Acquire);
    while active < MAX_PEEK_THREADS {
        match PEEK_THREADS.compare_exchange_weak(
            active,
            active + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Some(PeekPermit),
            Err(observed) => active = observed,
        }
    }
    None
}

/// Reads up to `count` entry names on a dedicated OS thread; dropping the returned receiver abandons a slow mount cleanly.
pub(crate) fn read_dir(path: String, count: usize) -> async_channel::Receiver<(Vec<String>, bool)> {
    let (done, ready) = async_channel::bounded(1);
    let Some(permit) = acquire_permit() else {
        return ready;
    };
    let _ = std::thread::Builder::new()
        .name("flea-net-peek".into())
        .spawn(move || {
            let _permit = permit;
            let result = match std::fs::read_dir(&path) {
                Ok(entries) => (
                    entries
                        .filter_map(Result::ok)
                        .take(count)
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect::<Vec<_>>(),
                    false,
                ),
                Err(_) => (Vec::new(), true),
            };
            let _ = done.try_send(result);
        });
    ready
}
