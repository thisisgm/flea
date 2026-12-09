use super::{
    directory::Scanned, queue::Queue, scan_batch::BatchReader, Index, Mutex, Ordering, Path,
    Queued, WalkProbes, WALK_THREADS,
};
use crate::backend::searchwalkread::Reader;

const EARLY_ROWS: usize = 10_000;
const BATCH_DIRS: usize = 16;
const BATCH_ROWS: usize = 1024;

pub(super) fn walk_local(
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    reader: &Reader<'_>,
    probes: &WalkProbes,
    pending: Vec<Queued>,
) -> usize {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, WALK_THREADS);
    walk_workers(out, root, hidden, reader, probes, pending, threads)
}

pub(super) fn walk_workers(
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    reader: &Reader<'_>,
    probes: &WalkProbes,
    pending: Vec<Queued>,
    threads: usize,
) -> usize {
    let queue = Queue::new(pending);
    let reader = BatchReader {
        index: out,
        root,
        hidden,
        reader,
        probes,
        watch: probes.watch.lock().unwrap().clone(),
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| scope.spawn(|| worker(&reader, &queue)))
            .collect();
        // The walk leaves existing row ids in place. Ranking supplies its own total order.
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .sum()
    })
}

fn worker(reader: &BatchReader<'_, '_>, queue: &Queue<Queued>) -> usize {
    let mut pending = Vec::with_capacity(BATCH_DIRS);
    let mut output = BatchOutput {
        reader,
        scanned: Vec::with_capacity(BATCH_DIRS),
        children: Vec::new(),
        dirs: 0,
        rows: 0,
    };
    loop {
        let limit = if reader.probes.indexed.load(Ordering::Relaxed) < EARLY_ROWS {
            1
        } else {
            BATCH_DIRS
        };
        if !queue.take(&mut pending, limit, &reader.probes.cancel) {
            return output.dirs;
        }
        reader.scan(
            &mut pending,
            &mut output,
            BatchOutput::scanned,
            BatchOutput::flush,
        );
        output.flush();
        queue.complete(&mut output.children);
    }
}

struct BatchOutput<'a, 'reader, 'mounts> {
    reader: &'a BatchReader<'reader, 'mounts>,
    scanned: Vec<Scanned>,
    children: Vec<Queued>,
    dirs: usize,
    rows: usize,
}

impl BatchOutput<'_, '_, '_> {
    fn scanned(&mut self, read: Scanned) {
        self.rows += read.len();
        self.scanned.push(read);
        if self.rows >= BATCH_ROWS {
            self.flush();
        }
    }

    fn flush(&mut self) {
        self.dirs += publish(self.reader, &mut self.scanned, &mut self.children);
        self.rows = 0;
    }
}

fn publish(
    reader: &BatchReader<'_, '_>,
    scanned: &mut Vec<Scanned>,
    children: &mut Vec<Queued>,
) -> usize {
    let mut dirs = 0;
    if !scanned.is_empty() && !reader.probes.cancel.load(Ordering::Relaxed) {
        let mut index = reader.index.lock().unwrap();
        for dir in scanned.iter_mut() {
            // A patch that takes the index lock after cancel cannot be overwritten by this walk.
            if reader.probes.cancel.load(Ordering::Relaxed) {
                break;
            }
            dirs += usize::from(dir.publish(&mut index, reader.hidden, children));
        }
        reader.probes.indexed.store(index.len(), Ordering::Relaxed);
    }
    scanned.clear();
    dirs
}

#[cfg(test)]
#[path = "searchwalk_local_tests.rs"]
mod tests;
