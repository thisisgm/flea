// Tag terms inside a live search session: the names are read once per row on a worker thread, never on the loop; local rows read direct and remote rows read under the mount bound.
use crate::backend::events::Event;
use crate::backend::search::{names_carry, split_query};
use crate::backend::searchindex::{is_hidden, Index};
use crate::backend::searchsession::Session;
#[cfg(test)]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use crate::backend::events::Sender;
use std::sync::{Arc, Mutex};

#[path = "searchtags_bound.rs"]
mod bound;
pub(crate) use bound::{dev_is_uniform_enotsup, Bound};
#[cfg(test)]
pub(crate) use bound::TAG_CHUNK;

// One lock and one batch of attribute reads per this many rows, so an answer never waits long on the cache.
const CHUNK: usize = 512;

#[path = "searchtags_worker.rs"]
mod worker;
use worker::{land, read_all};
#[cfg(test)]
use worker::reread;

const ADDED: usize = 1;
const REFRESHED: usize = 2;

#[derive(PartialEq, Eq)]
pub(super) enum Rewrite {
    None,
    Added,
    Refreshed,
}

// A query cut into its tag names (lowercased) and the text the fuzzy scorer sees; text is the query itself when no tag term stands.
pub(crate) struct Terms {
    pub tags: Vec<String>,
    pub text: String,
}

// Files whose tags Flea itself changed and one worker to re-read them: busy from the first read until the queue runs dry.
struct Rewrites {
    queue: Vec<Vec<u8>>,
    kind: usize,
    busy: bool,
    relevant_add: bool,
}

// The row-keyed names the worker has read so far: None is not read yet, an empty list is an untagged entry.
struct Pass {
    names: Mutex<Vec<Option<Vec<String>>>>,
    bound: Bound,
    // One lock decides who re-reads: the first worker takes the queue before it lands, a later write wakes a worker of its own.
    rewrites: Mutex<Rewrites>,
    done: AtomicBool,
    announced: AtomicBool,
    // Raised when a re-read has swapped its names in, spent by the one re-run of the standing query that owes it.
    rewritten: AtomicUsize,
    stop: Arc<AtomicBool>,
    // Bumped when a patch renumbers the rows, so a re-read that located its rows before it locates them again.
    epoch: AtomicUsize,
    // Raised when a bounded chunk fails and leaves rows unread, so the answer stays partial until a retry reads them; a patch that only adds rows never raises it.
    unread_failed: AtomicBool,
    // Test seams: attribute reads this pass made, so a query with no tag term can pin zero; and a gate that holds the worker before its first chunk.
    #[cfg(test)]
    reads: AtomicUsize,
    #[cfg(test)]
    held: AtomicBool,
}

impl Pass {
    fn new(len: usize, bound: Bound) -> Arc<Pass> {
        Arc::new(Pass {
            names: Mutex::new(vec![None; len]),
            bound,
            rewrites: Mutex::new(Rewrites { queue: Vec::new(), kind: 0, busy: true, relevant_add: false }),
            done: AtomicBool::new(false),
            announced: AtomicBool::new(false),
            rewritten: AtomicUsize::new(0),
            stop: Arc::new(AtomicBool::new(false)),
            epoch: AtomicUsize::new(0),
            unread_failed: AtomicBool::new(false),
            #[cfg(test)]
            reads: AtomicUsize::new(0),
            #[cfg(test)]
            held: AtomicBool::new(false),
        })
    }
}

// A session's tag state; dropping it stops the worker, so close and a patch end the pass with no call.
pub(crate) struct Tags {
    pass: Option<Arc<Pass>>,
    stopped: bool,
    events: Sender<Event>,
    // False while the last answer ran on a pass still reading, so its matches cannot seed a narrowing.
    whole: bool,
    // The unread retry's stamp: a new query or a patch arms it, the retry spends it, so its own landing never queues another.
    armed: bool,
    // Test seam: the next pass starts held.
    #[cfg(test)]
    hold: bool,
}

impl Drop for Tags {
    fn drop(&mut self) {
        if let Some(pass) = &self.pass {
            pass.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Tags {
    pub(crate) fn new(events: Sender<Event>) -> Tags {
        Tags { pass: None, stopped: false, events, whole: true, armed: true, #[cfg(test)] hold: false }
    }

    // Unmount keeps known tags but ends this scope's reads and retries until reopen.
    pub(crate) fn stop(&mut self) {
        self.stopped = true;
        self.whole = false;
        if let Some(pass) = &self.pass { pass.stop.store(true, Ordering::Relaxed); }
    }

    // A new query lets the unread retry fire once more.
    pub(crate) fn arm(&mut self) {
        self.armed = true;
    }

    // A patch moves row ids: a finished pass follows its rows and answers the added ones to queue; a pass still reading is dropped.
    pub(crate) fn carry(&mut self, index: &Index) -> Vec<Vec<u8>> {
        if self.stopped { return Vec::new(); }
        let Some(pass) = &self.pass else { return Vec::new() };
        if !pass.done.load(Ordering::Relaxed) {
            *self = Tags::new(self.events.clone());
            return Vec::new();
        }
        self.armed = true;
        let (moves, survivors) = index.last_patch();
        let mut names = pass.names.lock().unwrap();
        let mut next = std::mem::take(&mut *names);
        for &(at, last) in moves {
            if last < next.len() { next.swap_remove(at); }
        }
        next.resize(index.len(), None);
        // A re-read that found its rows under the old ids sees this and finds them again.
        pass.epoch.fetch_add(1, Ordering::Relaxed);
        *names = next;
        (survivors..index.len()).map(|row| index.raw(row)).collect()
    }

    // Queues the rows a patch added, so their names are read off the loop and the standing query is re-run once they are in.
    pub(crate) fn read_added(&mut self, added: Vec<Vec<u8>>, index: &Arc<Mutex<Index>>, query: Option<&str>) {
        if added.is_empty() { return; }
        let relevant = query.filter(|query| !Tags::terms(query).tags.is_empty()).is_some_and(|query| {
            let mut impact = super::searchdelta::PatchImpact::new(Some(query));
            added.iter().any(|path| {
                impact.push_bytes(path);
                impact.matched
            })
        });
        self.enqueue(added, index, ADDED, relevant);
    }

    pub(super) fn added_pending(&self, query: &str) -> bool {
        !self.stopped && self.pass.as_ref().is_some_and(|pass| {
            pass.rewrites.lock().unwrap().relevant_add && !Tags::terms(query).tags.is_empty()
        })
    }

    // Sample input: "TAG:red holiday" answers tags ["red"], text "holiday"; "bench" answers no tags and text "bench".
    pub(crate) fn terms(query: &str) -> Terms {
        let (tags, text) = split_query(query);
        let text = if tags.is_empty() { query.to_string() } else { text };
        Terms { tags, text }
    }

    // An extension scores only the previous matches: same tags, text grown, the previous answer saw every row, and no landed rewrite is unanswered.
    pub(crate) fn narrows(&self, last: &str, query: &str) -> bool {
        if last.is_empty() || !self.whole || self.pass.as_ref().is_some_and(|pass| pass.rewritten.load(Ordering::Relaxed) != 0) {
            return false;
        }
        let (before, now) = (Tags::terms(last), Tags::terms(query));
        before.tags == now.tags && now.text.starts_with(&before.text)
    }

    // Starts the worker on the first tagged query once the walk has landed; true while rows are unread, when the answer is partial.
    pub(crate) fn prepare(&mut self, terms: &Terms, index: &Arc<Mutex<Index>>, scope: &Path, body: &str, walking: bool) -> bool {
        if self.stopped { return false; }
        if terms.tags.is_empty() {
            self.whole = true;
            return false;
        }
        // The index is still growing, so a pass now would read a part of it; the landing re-run starts it.
        if walking {
            self.whole = false;
            return true;
        }
        let pass = match &self.pass {
            Some(pass) => Arc::clone(pass),
            None => {
                let len = index.lock().unwrap().len();
                let pass = Pass::new(len, Bound::new(scope, body));
                #[cfg(test)]
                pass.held.store(self.hold, Ordering::Relaxed);
                let (worker, index, events) = (Arc::clone(&pass), Arc::clone(index), self.events.clone());
                std::thread::spawn(move || read_all(&worker, &index, len, &events));
                self.pass = Some(Arc::clone(&pass));
                pass
            }
        };
        // A failed bounded chunk left rows unread: the answer stays partial and the missing rows are queued for one re-read per query. Rows a patch added without any failure keep the old whole answer.
        if pass.done.load(Ordering::Relaxed) && pass.unread_failed.load(Ordering::Relaxed) {
            let unread: Vec<bool> = pass.names.lock().unwrap().iter().map(Option::is_none).collect();
            let missing: Vec<Vec<u8>> = {
                let index = index.lock().unwrap();
                (0..index.len()).filter(|&row| unread.get(row).is_some_and(|unread| *unread)).map(|row| index.raw(row)).collect()
            };
            if missing.is_empty() {
                pass.unread_failed.store(false, Ordering::Relaxed);
            } else {
                self.whole = false;
                let armed = std::mem::take(&mut self.armed);
                if armed {
                    self.refresh(missing, index);
                }
                // Walking while a read is in flight, and in the call that armed one, whose landing the loop answers even if the worker already cleared busy; a spent retry leaves the answer final and partial until a query or patch re-arms.
                return armed || pass.rewrites.lock().unwrap().busy;
            }
        }
        self.whole = pass.done.load(Ordering::Relaxed);
        !self.whole
    }

    // Keeps the hits whose entry carries every named tag; a row the worker has not reached yet carries none, so with no pass none is kept.
    pub(crate) fn keep(&self, hits: &mut Vec<(i32, u32)>, terms: &Terms) {
        if terms.tags.is_empty() {
            return;
        }
        let Some(pass) = &self.pass else {
            hits.clear();
            return;
        };
        let names = pass.names.lock().unwrap();
        hits.retain(|&(_, row)| matches!(names.get(row as usize), Some(Some(have)) if names_carry(have, &terms.tags)));
    }

    // An own tag write: the named files' rows get their names re-read off the loop and swapped in whole. With no pass open it reads nothing.
    fn refresh(&mut self, rels: Vec<Vec<u8>>, index: &Arc<Mutex<Index>>) {
        self.enqueue(rels, index, REFRESHED, false);
    }

    fn enqueue(&mut self, rels: Vec<Vec<u8>>, index: &Arc<Mutex<Index>>, kind: usize, relevant_add: bool) {
        if self.stopped { return; }
        let Some(pass) = &self.pass else { return };
        let mut rewrites = pass.rewrites.lock().unwrap();
        rewrites.queue.extend(rels);
        rewrites.kind |= kind;
        rewrites.relevant_add |= relevant_add;
        // A worker already running drains this too, before it lands, so a write during the first read is never lost.
        if !rewrites.busy {
            rewrites.busy = true;
            let (worker, index, events) = (Arc::clone(pass), Arc::clone(index), self.events.clone());
            std::thread::spawn(move || land(&worker, &index, &events, false));
        }
    }

    pub(super) fn take_rewrite(&self, standing: &str) -> Rewrite {
        let landed = self.pass.as_ref().map_or(0, |pass| pass.rewritten.swap(0, Ordering::Relaxed));
        if landed == 0 || Tags::terms(standing).tags.is_empty() {
            Rewrite::None
        } else if landed == ADDED {
            Rewrite::Added
        } else {
            Rewrite::Refreshed
        }
    }

    #[cfg(test)]
    pub(crate) fn rewrite_due(&self, standing: &str) -> bool {
        self.take_rewrite(standing) != Rewrite::None
    }

    // Explicit rewrites can also change the tags displayed on an existing match.
    pub(crate) fn rewrite_pending(&self, standing: &str) -> bool {
        let refreshed = self.pass.as_ref().is_some_and(|pass| {
            pass.rewritten.load(Ordering::Relaxed) & REFRESHED != 0
        });
        refreshed && !Tags::terms(standing).tags.is_empty()
    }

    #[cfg(test)]
    fn install_pass_for_test(&mut self, pass: Arc<Pass>) { self.pass = Some(pass); }

    #[cfg(test)]
    pub(crate) fn mark_rewritten_for_test(&self) {
        if let Some(pass) = &self.pass { pass.rewritten.store(REFRESHED, Ordering::Relaxed); }
    }

    // Existing partial reason when an unreadable mount left rows unread on a tagged query.
    pub(crate) fn partial_reason(&self, terms: &Terms) -> Option<&'static str> {
        if terms.tags.is_empty() {
            return None;
        }
        self.pass
            .as_ref()
            .filter(|pass| pass.unread_failed.load(Ordering::Relaxed))
            .map(|_| "unreadable")
    }

    // True once after the worker finished, so the loop re-runs the standing query exactly once.
    pub(crate) fn poll_read(&self) -> bool {
        if self.stopped { return false; }
        self.pass.as_ref().is_some_and(|pass| pass.done.load(Ordering::Relaxed) && !pass.announced.swap(true, Ordering::Relaxed))
    }
}

impl Session {
    // Own tag writes: an open tag pass re-reads exactly these files' names, then the standing tagged query is re-run once; no pass reads nothing.
    pub(crate) fn note_tags_written(&mut self, written: &[PathBuf]) {
        let rels: Vec<Vec<u8>> =
            written.iter().filter_map(|path| path.strip_prefix(&self.scope).ok()).map(|rel| rel.as_os_str().as_bytes().to_vec()).collect();
        if !rels.is_empty() {
            self.tags.refresh(rels, &self.index);
        }
    }
}

// The tags of one directory's entries, one bounded call per chunk, parallel to `entries`.
#[cfg(test)]
pub(crate) fn read_tags(dir: &Path, body: &str, entries: &[(OsString, bool)], hidden: bool) -> Vec<Vec<String>> {
    let bound = Bound::new(dir, body);
    read_dir_tags(&bound, Path::new(""), entries, hidden)
}

pub(crate) fn read_dir_tags(bound: &Bound, rel_dir: &Path, entries: &[(OsString, bool)], hidden: bool) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new(); entries.len()];
    let wanted: Vec<usize> = (0..entries.len()).filter(|&i| hidden || !is_hidden(&entries[i].0)).collect();
    if wanted.is_empty() {
        return out;
    }
    let rels: Vec<Vec<u8>> = wanted
        .iter()
        .map(|&i| {
            if rel_dir.as_os_str().is_empty() {
                entries[i].0.as_bytes().to_vec()
            } else {
                rel_dir.join(&entries[i].0).into_os_string().into_encoded_bytes()
            }
        })
        .collect();
    #[cfg(test)]
    if bound.is_pure_local() {
        for _ in wanted.chunks(TAG_CHUNK) {
            super::iomount::note_call();
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    for (i, tags) in wanted.into_iter().zip(bound.read(&rels, &stop)) {
        if let Some(tags) = tags {
            out[i] = tags;
        }
    }
    out
}

// Chunks the names the walk can match through `read`; a chunk that answers None ends the reads and leaves the rest untagged.
#[cfg(test)]
pub(crate) fn tags_in_chunks(entries: &[(OsString, bool)], hidden: bool, mut read: impl FnMut(&[&OsStr]) -> Option<Vec<Vec<String>>>) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new(); entries.len()];
    // A dot name the hidden rule drops is never read, so it costs no call.
    let wanted: Vec<usize> = (0..entries.len()).filter(|&i| hidden || !is_hidden(&entries[i].0)).collect();
    for chunk in wanted.chunks(TAG_CHUNK) {
        let names: Vec<&OsStr> = chunk.iter().map(|&i| entries[i].0.as_os_str()).collect();
        let Some(read_tags) = read(&names) else { break };
        for (&i, tags) in chunk.iter().zip(read_tags) {
            out[i] = tags;
        }
    }
    out
}

#[cfg(test)]
#[path = "searchtags_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "searchtags_write_tests.rs"]
mod write_tests;

#[cfg(test)]
#[path = "searchtagcancel_tests.rs"]
mod cancel_tests;
#[cfg(test)]
#[path = "searchtags_remote_tests.rs"]
mod remote_tests;
