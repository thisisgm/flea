//! Recursive name search: a background walk fills one arena, and each query ranks it in place.
use super::listing::Listing;
use super::platform::DirEntry;
use super::walk::{walk, Node, Visitor};
use memchr::memmem::Finder;
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

const MAX_INDEXED: usize = 250_000;
const BATCH: usize = 256;

/// 64-bit character signature over already-folded bytes so queries reject non-matching paths in 1 cycle
/// without touching the string arena.
#[inline]
fn char_bits(bytes: &[u8]) -> u64 {
    let mut mask = 0u64;
    for &b in bytes {
        mask |= 1u64 << (b & 63);
    }
    mask
}

/// Relative `/`-separated paths, the same text ASCII-folded at the same offsets, a 64-bit char mask,
/// and compact 8-byte spans (`start`, `base_off`, `len`).
#[derive(Default)]
struct Index {
    rows: Listing,
    folded: String,
    spans: Vec<(u32, u16, u16)>,
    bits: Vec<u64>,
}

impl Index {
    fn push(&mut self, rel: &str, base: usize, dir: bool, size: u64, mtime: i64) {
        let (Ok(base_off), Ok(len)) = (u16::try_from(base), u16::try_from(rel.len())) else {
            return;
        };
        let start = self.folded.len();
        self.folded.push_str(rel);
        self.folded[start..].make_ascii_lowercase();
        let bits = char_bits(&self.folded.as_bytes()[start..]);
        self.spans.push((start as u32, base_off, len));
        self.bits.push(bits);
        self.rows.push(rel, dir, size, mtime);
    }

    fn append(&mut self, batch: &mut Self) {
        if batch.spans.is_empty() {
            return;
        }
        let shift = self.folded.len() as u32;
        self.folded.push_str(&batch.folded);
        self.spans.reserve(batch.spans.len());
        self.spans
            .extend(batch.spans.iter().map(|&(s, b, l)| (s + shift, b, l)));
        self.bits.extend_from_slice(&batch.bits);
        self.rows.append(&mut batch.rows);
        batch.folded.clear();
        batch.spans.clear();
        batch.bits.clear();
    }
}

#[derive(Default)]
struct Walked {
    index: Mutex<Index>,
    scanned: AtomicUsize,
    done: AtomicBool,
    cancelled: AtomicBool,
    capped: AtomicBool,
}

const SCAN_BATCH: usize = 64;

struct Collect {
    hidden: bool,
    batch: Index,
    scratch: String,
    uncounted: usize,
    walked: Arc<Walked>,
}

impl Collect {
    fn flush(&mut self) {
        if self.uncounted > 0 {
            let prev = self
                .walked
                .scanned
                .fetch_add(self.uncounted, Ordering::Relaxed);
            if prev.saturating_add(self.uncounted) >= MAX_INDEXED {
                self.walked.scanned.store(MAX_INDEXED, Ordering::Relaxed);
                self.walked.capped.store(true, Ordering::Release);
            }
            self.uncounted = 0;
        }
        if !self.batch.spans.is_empty() {
            self.walked
                .index
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .append(&mut self.batch);
        }
    }
}

impl Visitor<String> for Collect {
    fn entry(
        &mut self,
        parent: &Node<String>,
        entry: &DirEntry<'_>,
    ) -> ControlFlow<(), Option<String>> {
        if entry.hidden && !self.hidden {
            return ControlFlow::Continue(None);
        }
        self.uncounted += 1;
        if self.uncounted >= SCAN_BATCH {
            let prev = self
                .walked
                .scanned
                .fetch_add(self.uncounted, Ordering::Relaxed);
            self.uncounted = 0;
            if prev >= MAX_INDEXED {
                self.walked.scanned.store(MAX_INDEXED, Ordering::Relaxed);
                self.walked.capped.store(true, Ordering::Release);
                return ControlFlow::Break(());
            }
        }
        let name = entry.text();
        self.scratch.clear();
        if !parent.carry.is_empty() {
            self.scratch.push_str(&parent.carry);
            self.scratch.push('/');
        }
        let base = self.scratch.len();
        self.scratch.push_str(&name);
        let dir = entry.kind.is_dir();
        self.batch.push(
            &self.scratch,
            base,
            dir,
            if dir { 0 } else { entry.size },
            entry.mtime,
        );
        if self.batch.spans.len() >= BATCH {
            self.flush();
        }
        ControlFlow::Continue(dir.then(|| self.scratch.clone()))
    }
}

impl Drop for Collect {
    fn drop(&mut self) {
        self.flush();
    }
}

pub struct Session {
    pub wire: String,
    pub scope: PathBuf,
    walked: Arc<Walked>,
    hidden: bool,
    /// What the last query kept, reused when the next one only narrows it.
    last: Option<(String, usize, Vec<u32>)>,
}

pub struct Found {
    pub rows: Listing,
    pub scanned: usize,
    pub ms: f64,
    pub walking: bool,
    pub reason: &'static str,
}

impl Session {
    fn new(wire: String, scope: PathBuf, hidden: bool) -> Self {
        Self {
            wire,
            scope,
            walked: Arc::default(),
            hidden,
            last: None,
        }
    }

    pub fn open(wire: String, scope: PathBuf, hidden: bool) -> Self {
        let session = Self::new(wire, scope, hidden);
        let (walked, scope) = (Arc::clone(&session.walked), session.scope.clone());
        let started = std::thread::Builder::new()
            .name("flea-search".into())
            .spawn(move || index(walked, scope, hidden));
        if started.is_err() {
            session.walked.done.store(true, Ordering::Release);
        }
        session
    }

    /// Walks first, then answers: the synchronous `search` request.
    pub fn whole(wire: String, scope: PathBuf, hidden: bool) -> Self {
        let session = Self::new(wire, scope, hidden);
        index(
            Arc::clone(&session.walked),
            session.scope.clone(),
            session.hidden,
        );
        session
    }

    pub fn cancel(&self) {
        self.walked.cancelled.store(true, Ordering::Release);
    }

    pub fn scanned(&self) -> usize {
        self.walked.scanned.load(Ordering::Relaxed)
    }

    pub fn query(&mut self, query: &str) -> Found {
        let started = Instant::now();
        let walking = !self.walked.done.load(Ordering::Acquire);
        let folded = query.trim().to_ascii_lowercase();
        let tokens: Vec<&str> = folded.split_whitespace().collect();
        let query_bits = tokens
            .iter()
            .fold(0u64, |acc, token| acc | char_bits(token.as_bytes()));
        let finders: Vec<Finder<'_>> = tokens.iter().map(Finder::new).collect();
        let index = self
            .walked
            .index
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let total = index.spans.len();
        let mut hits: Vec<(u8, u32, u32)> = Vec::new();
        let mut consider = |at: u32| {
            let idx = at as usize;
            if (index.bits[idx] & query_bits) != query_bits {
                return;
            }
            let (start, base_off, len) = index.spans[idx];
            let start = start as usize;
            let rel = &index.folded.as_bytes()[start..start + len as usize];
            if let Some(score) = score(rel, base_off as usize, &folded, &tokens, &finders) {
                hits.push((score, u32::from(len), at));
            }
        };
        match &self.last {
            // Typing on only ever removes matches, so only the last ones and whatever was indexed since are read.
            Some((before, seen, kept))
                if !before.is_empty() && folded.starts_with(before.as_str()) =>
            {
                kept.iter().copied().for_each(&mut consider);
                (*seen as u32..total as u32).for_each(&mut consider);
            }
            _ => (0..total as u32).for_each(&mut consider),
        }
        let name = |at: u32| index.rows.name(at as usize).unwrap_or_default();
        hits.sort_unstable_by(|a, b| {
            (a.0, a.1)
                .cmp(&(b.0, b.1))
                .then_with(|| name(a.2).cmp(name(b.2)))
        });
        let name_bytes: usize = hits.iter().map(|&(_, len, _)| len as usize).sum();
        let mut rows = Listing::with_capacity(hits.len(), name_bytes);
        for &(_, _, at) in &hits {
            rows.push_from(&index.rows, at as usize, name(at));
        }
        drop(index);
        self.last = Some((folded, total, hits.into_iter().map(|hit| hit.2).collect()));
        let reason = if self.walked.cancelled.load(Ordering::Acquire) {
            "cancelled"
        } else if self.walked.capped.load(Ordering::Acquire) {
            "limit"
        } else if walking {
            "walking"
        } else {
            ""
        };
        Found {
            rows,
            scanned: self.scanned(),
            ms: started.elapsed().as_secs_f64() * 1000.0,
            walking,
            reason,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
        let large = self.walked.scanned.load(Ordering::Relaxed) > 2000;
        if large && Arc::strong_count(&self.walked) == 1 {
            // Reclaim search index arenas once the session closes so idle RAM stays flat.
            let mut index = self
                .walked
                .index
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *index = Index::default();
            drop(index);
            crate::heap::give_back();
        }
    }
}

fn index(walked: Arc<Walked>, scope: PathBuf, hidden: bool) {
    let roots = vec![Node {
        path: scope,
        carry: String::new(),
    }];
    let stop = || walked.cancelled.load(Ordering::Acquire);
    drop(walk(roots, &stop, || Collect {
        hidden,
        batch: Index::default(),
        scratch: String::new(),
        uncounted: 0,
        walked: Arc::clone(&walked),
    }));
    walked.done.store(true, Ordering::Release);
}

/// Lower is better: the name itself, then its start, a word in it, anywhere in it, and last the path.
fn score(
    rel: &[u8],
    base: usize,
    query: &str,
    tokens: &[&str],
    finders: &[Finder<'_>],
) -> Option<u8> {
    let leaf = &rel[base..];
    match (tokens, finders) {
        ([], _) => Some(100),
        ([token], [finder]) => {
            let at = finder.find(rel)?;
            if leaf == token.as_bytes() {
                return Some(0);
            }
            if leaf.starts_with(token.as_bytes()) {
                return Some(10);
            }
            let in_leaf = if at >= base {
                Some(at - base)
            } else {
                finder.find(leaf)
            };
            Some(match in_leaf {
                Some(at) if matches!(leaf[at - 1], b' ' | b'-' | b'_' | b'.') => 20,
                Some(_) => 30,
                None => 50,
            })
        }
        _ => {
            if !finders.iter().all(|finder| finder.find(rel).is_some()) {
                return None;
            }
            Some(if leaf.starts_with(query.as_bytes()) {
                5
            } else if finders.iter().all(|finder| finder.find(leaf).is_some()) {
                25
            } else {
                60
            })
        }
    }
}

/// Where each of `rows` in `before` sits in `now`, dropping any that left.
pub fn remap(
    before: &Listing,
    now: &Listing,
    rows: &[usize],
    cursor: usize,
) -> (Vec<usize>, Option<usize>) {
    let wanted: HashMap<&str, ()> = rows
        .iter()
        .chain([&cursor])
        .filter_map(|&at| Some((before.name(at)?, ())))
        .collect();
    let mut found: HashMap<&str, usize> = HashMap::with_capacity(wanted.len());
    for (at, name) in now.names().enumerate() {
        if found.len() == wanted.len() {
            break;
        }
        if wanted.contains_key(name) {
            found.entry(name).or_insert(at);
        }
    }
    let place = |at: usize| before.name(at).and_then(|name| found.get(name).copied());
    (
        rows.iter().filter_map(|&at| place(at)).collect(),
        place(cursor),
    )
}
