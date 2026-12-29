use foldhash::quality::RandomState;
use super::{Event, Index, Mutex, Ordering, Pass, Sender, CHUNK};

type HashSet<T> = std::collections::HashSet<T, RandomState>;

// The worker: each indexed row's tags once, in chunks, then the landing event the loop answers the standing query on.
pub(super) fn read_all(pass: &Pass, index: &Mutex<Index>, len: usize, events: &Sender<Event>) {
    let mut row = 0;
    #[cfg(test)]
    while pass.held.load(Ordering::Acquire) && !pass.stop.load(Ordering::Relaxed) {
        std::thread::yield_now();
    }
    while row < len {
        if pass.stop.load(Ordering::Relaxed) {
            return;
        }
        let end = (row + CHUNK).min(len);
        let rels: Vec<Vec<u8>> = {
            let index = index.lock().unwrap();
            // A patch may have shortened the index; its reset stops this pass, but the chunk in hand must not read past the end.
            (row..end.min(index.len())).map(|at| index.raw(at)).collect()
        };
        if rels.is_empty() {
            return;
        }
        let read = pass.bound.read(&rels, &pass.stop);
        #[cfg(test)]
        pass.reads.fetch_add(read.len(), Ordering::Relaxed);
        if pass.stop.load(Ordering::Relaxed) { return; }
        if read.iter().any(Option::is_none) {
            pass.unread_failed.store(true, Ordering::Relaxed);
        }
        let mut names = pass.names.lock().unwrap();
        for (offset, have) in read.into_iter().enumerate() {
            if let Some(tags) = have {
                names[row + offset] = Some(tags);
            }
        }
        row = end;
    }
    land(pass, index, events, true);
}

// Re-reads each queued write until the queue is dry, then announces: the first worker also marks the pass done under the same lock.
pub(super) fn land(pass: &Pass, index: &Mutex<Index>, events: &Sender<Event>, first: bool) {
    let mut landed = 0;
    loop {
        if pass.stop.load(Ordering::Relaxed) {
            return;
        }
        let (rels, kind) = {
            let mut rewrites = pass.rewrites.lock().unwrap();
            if rewrites.queue.is_empty() {
                // Publish the landed writes before clearing the hold, under the same lock.
                pass.rewritten.fetch_or(landed, Ordering::Relaxed);
                pass.announced.store(false, Ordering::Relaxed);
                rewrites.relevant_add = false;
                rewrites.busy = false;
                if first {
                    pass.done.store(true, Ordering::Relaxed);
                }
                break;
            }
            (std::mem::take(&mut rewrites.queue), std::mem::take(&mut rewrites.kind))
        };
        reread(pass, index, rels);
        landed |= kind;
    }
    let _ = events.send(Event::SearchWalked);
}

// Finds the written files' rows in chunks, reads their names, and swaps them in under one lock: the old names stand until then.
pub(super) fn reread(pass: &Pass, index: &Mutex<Index>, rels: Vec<Vec<u8>>) {
    let want: HashSet<Vec<u8>> = rels.into_iter().collect();
    loop {
        if pass.stop.load(Ordering::Relaxed) { return; }
        let epoch = pass.epoch.load(Ordering::Relaxed);
        let mut found: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut row = 0;
        loop {
            if pass.stop.load(Ordering::Relaxed) { return; }
            let index = index.lock().unwrap();
            let end = (row + CHUNK).min(index.len());
            found.extend((row..end).filter(|&at| want.contains(&index.raw(at))).map(|at| (at, index.raw(at))));
            if end >= index.len() || found.len() == want.len() {
                break;
            }
            row = end;
        }
        let paths: Vec<Vec<u8>> = found.iter().map(|(_, rel)| rel.clone()).collect();
        let have = pass.bound.read(&paths, &pass.stop);
        #[cfg(test)]
        pass.reads.fetch_add(have.len(), Ordering::Relaxed);
        if pass.stop.load(Ordering::Relaxed) { return; }
        let mut names = pass.names.lock().unwrap();
        // A patch renumbered the rows while they were read, so the ids in hand are stale: locate and read again.
        if pass.epoch.load(Ordering::Relaxed) != epoch {
            continue;
        }
        // A failed re-read drops the slot's old names, so the row reads unread and partial until a retry, never whole on stale tags.
        let mut failed = false;
        for ((at, _), have) in found.iter().zip(have) {
            match (have, names.get_mut(*at)) {
                (Some(have), Some(slot)) => *slot = Some(have),
                (None, Some(slot)) => {
                    *slot = None;
                    failed = true;
                }
                _ => {}
            }
        }
        if failed {
            pass.unread_failed.store(true, Ordering::Relaxed);
        }
        return;
    }
}
