use super::{
    prep::{DirHint, LocalQueued, PrepBatch, WalkSeeds},
    queue::Queue,
    scan_batch::BatchReader,
    Class, Index, Mutex, Ordering, Path, Queued, WalkProbes, WALK_THREADS,
};
use crate::backend::searchnames::{Refusal, EMPTY};
use crate::backend::searchread::Directory;
use crate::backend::searchwalkread::Reader;

const EARLY_ROWS: usize = 10_000;
const BATCH_DIRS: usize = 16;
const BATCH_ROWS: usize = 4096;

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
    let seeds = out
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .walk_seeds();
    let initial = pending
        .into_iter()
        .map(|(dir, parent)| LocalQueued {
            dir,
            parent,
            hint: None,
        })
        .collect();
    let queue = Queue::new(initial);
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
            .map(|_| scope.spawn(|| worker(&reader, &queue, seeds.clone())))
            .collect();
        // The walk leaves existing row ids in place. Ranking supplies its own total order.
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .sum()
    })
}

fn worker(reader: &BatchReader<'_, '_>, queue: &Queue<LocalQueued>, seeds: WalkSeeds) -> usize {
    let mut pending = Vec::with_capacity(BATCH_DIRS);
    let mut dir_buf = Directory::default();
    let mut output = BatchOutput {
        reader,
        batch: PrepBatch::new(seeds),
        children: Vec::new(),
        dirs: 0,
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
        output.scan(&mut pending, &mut dir_buf);
        queue.complete(&mut output.children);
    }
}

struct BatchOutput<'a, 'reader, 'mounts> {
    reader: &'a BatchReader<'reader, 'mounts>,
    batch: PrepBatch,
    children: Vec<LocalQueued>,
    dirs: usize,
}

impl BatchOutput<'_, '_, '_> {
    fn scan(&mut self, pending: &mut Vec<LocalQueued>, dir_buf: &mut Directory) {
        let staged = self.reader.scan(
            pending,
            dir_buf,
            self,
            BatchOutput::scanned,
            BatchOutput::flush,
        );
        self.flush();
        if let Err(reason) = staged {
            self.reader.index.lock().unwrap().mark_partial(reason);
        }
    }

    fn scanned(
        &mut self,
        dir: &Path,
        rel: std::path::PathBuf,
        read: &Directory,
        class: Class,
        hint: Option<DirHint>,
    ) -> Result<(), Refusal> {
        self.batch
            .push_directory(dir, rel, read, self.reader.hidden, class, hint)?;
        if self.batch.row_count() >= BATCH_ROWS {
            self.flush();
        }
        Ok(())
    }

    fn flush(&mut self) {
        self.dirs += publish(self.reader, &mut self.batch, &mut self.children);
    }
}

fn publish(
    reader: &BatchReader<'_, '_>,
    batch: &mut PrepBatch,
    children: &mut Vec<LocalQueued>,
) -> usize {
    let mut dirs = 0;
    if !batch.is_empty() && !reader.probes.cancel.load(Ordering::Relaxed) {
        let (view, prepared_dirs, subdirs, resolved) = batch.publish_parts();
        let mut index = reader.index.lock().unwrap();
        let mut force_slow = false;
        for dir in prepared_dirs {
            // A patch that takes the index lock after cancel cannot be overwritten by this walk.
            if reader.probes.cancel.load(Ordering::Relaxed) {
                break;
            }
            if children.try_reserve(dir.subdirs_range.len()).is_err() {
                index.mark_partial("allocation");
                break;
            }
            let (pushed, parent) = index.push_prepared_dir(&view, dir, resolved, &mut force_slow);
            if pushed {
                dirs += 1;
                let epoch = index.epoch;
                for sub in &mut subdirs[dir.subdirs_range.clone()] {
                    let name_id = resolved[sub.local_name as usize];
                    let hint = (name_id != EMPTY).then_some(DirHint {
                        epoch,
                        parent_block: parent,
                        name_id,
                    });
                    children.push(LocalQueued {
                        dir: std::mem::take(&mut sub.path),
                        parent: sub.class.take(),
                        hint,
                    });
                }
            } else {
                force_slow = true;
            }
        }
        reader.probes.publish_indexed(index.len());
    }
    batch.clear();
    dirs
}

#[cfg(test)]
#[path = "searchwalk_local_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchwalk_publish_tests.rs"]
mod publish_tests;
