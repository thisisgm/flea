// One bounded prefix cache of highlighted code, keyed by source identity and content revision.
use super::Source;
use crate::backend::sgr::{self, Line};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// Maximum highlighted bytes plus line index kept in the single cache slot.
pub(super) const CACHE_BYTES: usize = 8 * 1024 * 1024;
// Idle duration before a cached prefix is dropped and its pages returned to the OS.
const IDLE: Duration = Duration::from_secs(30);

pub(super) struct Prefix {
    raw: Vec<u8>,
    starts: Vec<u32>,
    roles: Vec<u8>,
    covered: usize,
    complete: bool,
    pub(super) total: Option<usize>,
}

impl Prefix {
    pub(super) fn new(
        mut raw: Vec<u8>,
        covered: usize,
        complete: bool,
        total: Option<usize>,
    ) -> Self {
        let (mut starts, mut roles) = sgr::index(&raw);
        raw.shrink_to_fit();
        starts.shrink_to_fit();
        roles.shrink_to_fit();
        Self {
            raw,
            starts,
            roles,
            covered,
            complete,
            total,
        }
    }

    pub(super) fn covers(&self, end: usize) -> bool {
        self.complete || end <= self.covered
    }

    pub(super) fn window(&self, first: usize, count: usize) -> Vec<Line> {
        let start = first.saturating_sub(1);
        if start >= self.starts.len() || count == 0 {
            return Vec::new();
        }
        let end = start.saturating_add(count).min(self.starts.len());
        let begin = self.starts[start] as usize;
        let finish = if end < self.starts.len() {
            self.starts[end] as usize
        } else {
            self.raw.len()
        };
        sgr::parse_from(&self.raw[begin..finish], self.roles[start])
    }

    pub(super) fn bytes(&self) -> usize {
        self.raw.len() + self.starts.len() * 4 + self.roles.len()
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Key {
    File(String),
    Text { name: String, lang: String },
}

impl Key {
    fn of(source: &Source) -> Self {
        match source {
            Source::File(path) => Key::File(path.clone()),
            Source::Text { name, lang, .. } => Key::Text {
                name: name.clone(),
                lang: lang.clone(),
            },
        }
    }
}

// Empty text or path is the client closing the slot, so drop the cached prefix at once.
fn closes(source: &Source) -> bool {
    match source {
        Source::File(path) => path.is_empty(),
        Source::Text { text, .. } => text.is_empty(),
    }
}

struct Entry {
    key: Key,
    rev: u128,
    prefix: Option<Arc<Prefix>>,
    capped: bool,
    last: Instant,
}

impl Entry {
    fn new(key: Key, rev: u128, prefix: Option<Arc<Prefix>>, capped: bool) -> Self {
        Self {
            key,
            rev,
            prefix,
            capped,
            last: Instant::now(),
        }
    }

    fn has_prefix(&self) -> bool {
        self.prefix.is_some()
    }
}

struct State {
    active: Option<Key>,
    entry: Option<Entry>,
    epoch: u64,
    stopped: bool,
}

struct Inner {
    state: Mutex<State>,
    wake: Condvar,
    reaper: AtomicBool,
    idle: Duration,
}

pub(super) struct CodeCache(Arc<Inner>);

static GLOBAL: LazyLock<CodeCache> = LazyLock::new(|| CodeCache::with_idle(IDLE));

pub(super) fn global() -> &'static CodeCache {
    &GLOBAL
}

pub(super) struct Turn {
    key: Option<Key>,
    epoch: u64,
}

pub(super) enum Look {
    Hit(Arc<Prefix>),
    Prefix {
        target: usize,
        known_total: Option<usize>,
    },
    Bounded {
        remember: bool,
    },
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn drop_entry(dropped: Option<Entry>) {
    let had_prefix = dropped.as_ref().is_some_and(Entry::has_prefix);
    drop(dropped);
    if had_prefix {
        flea::heap::give_back();
    }
}

impl Drop for CodeCache {
    fn drop(&mut self) {
        let dropped = {
            let mut state = lock(&self.0.state);
            state.stopped = true;
            state.entry.take()
        };
        self.0.wake.notify_all();
        drop_entry(dropped);
    }
}

impl CodeCache {
    pub(super) fn with_idle(idle: Duration) -> Self {
        Self(Arc::new(Inner {
            state: Mutex::new(State {
                active: None,
                entry: None,
                epoch: 0,
                stopped: false,
            }),
            wake: Condvar::new(),
            reaper: AtomicBool::new(false),
            idle,
        }))
    }

    pub(super) fn start(&self, source: &Source) -> Turn {
        let now = Instant::now();
        let (turn, dropped) = {
            let mut state = lock(&self.0.state);
            let mut dropped = prune(&mut state, now, self.0.idle);
            if closes(source) {
                if state.active.take().is_some() || state.entry.is_some() {
                    state.epoch += 1;
                }
                dropped = state.entry.take().or(dropped);
                (
                    Turn {
                        key: None,
                        epoch: state.epoch,
                    },
                    dropped,
                )
            } else {
                let key = Key::of(source);
                if state.active.as_ref() != Some(&key) {
                    state.epoch += 1;
                    state.active = Some(key.clone());
                    dropped = state.entry.take().or(dropped);
                }
                (
                    Turn {
                        key: Some(key),
                        epoch: state.epoch,
                    },
                    dropped,
                )
            }
        };
        self.retire(dropped);
        turn
    }

    pub(super) fn lookup(&self, turn: &Turn, rev: u128, first: usize, end: usize) -> Look {
        let Some(key) = &turn.key else {
            return Look::Bounded { remember: false };
        };
        let now = Instant::now();
        let (look, dropped) = {
            let mut state = lock(&self.0.state);
            let mut dropped = prune(&mut state, now, self.0.idle);
            if state.epoch != turn.epoch {
                (Look::Bounded { remember: false }, dropped)
            } else if let Some(entry) = &mut state.entry
                && entry.key == *key
                && entry.rev == rev
            {
                entry.last = now;
                let next = match &entry.prefix {
                    Some(prefix) if prefix.covers(end) => Look::Hit(Arc::clone(prefix)),
                    _ if entry.capped => Look::Bounded { remember: false },
                    Some(prefix) => Look::Prefix {
                        target: end.max(prefix.covered.saturating_mul(2)),
                        known_total: prefix.total,
                    },
                    None => Look::Prefix {
                        target: end,
                        known_total: None,
                    },
                };
                (next, dropped)
            } else {
                dropped = state.entry.take().or(dropped);
                let next = if first == 1 {
                    Look::Prefix {
                        target: end,
                        known_total: None,
                    }
                } else {
                    Look::Bounded { remember: true }
                };
                (next, dropped)
            }
        };
        self.retire(dropped);
        look
    }

    pub(super) fn remember(&self, turn: &Turn, rev: u128) {
        let Some(key) = &turn.key else { return };
        let mut state = lock(&self.0.state);
        if state.epoch == turn.epoch && state.entry.is_none() {
            state.entry = Some(Entry::new(key.clone(), rev, None, false));
        }
    }

    pub(super) fn mark_capped(&self, turn: &Turn, rev: u128) {
        let Some(key) = &turn.key else { return };
        let mut state = lock(&self.0.state);
        if state.epoch != turn.epoch {
            return;
        }
        if let Some(entry) = &mut state.entry
            && entry.key == *key
            && entry.rev == rev
        {
            entry.capped = true;
            entry.last = Instant::now();
        } else {
            state.entry = Some(Entry::new(key.clone(), rev, None, true));
        }
    }

    pub(super) fn install(&self, turn: &Turn, rev: u128, prefix: Arc<Prefix>) {
        let Some(key) = &turn.key else { return };
        if prefix.bytes() > CACHE_BYTES {
            self.mark_capped(turn, rev);
            return;
        }
        let dropped = {
            let mut state = lock(&self.0.state);
            if state.epoch != turn.epoch {
                return;
            }
            state
                .entry
                .replace(Entry::new(key.clone(), rev, Some(prefix), false))
        };
        self.ensure_reaper();
        self.0.wake.notify_one();
        drop_entry(dropped);
    }

    fn retire(&self, dropped: Option<Entry>) {
        if dropped.as_ref().is_some_and(Entry::has_prefix) {
            self.0.wake.notify_one();
        }
        drop_entry(dropped);
    }

    fn ensure_reaper(&self) {
        if self.0.reaper.swap(true, Ordering::AcqRel) {
            return;
        }
        let inner = Arc::downgrade(&self.0);
        std::thread::spawn(move || loop {
            let Some(inner) = inner.upgrade() else { return };
            let dropped = {
                let mut state = lock(&inner.state);
                loop {
                    if state.stopped {
                        return;
                    }
                    match state.entry.as_ref() {
                        Some(entry) if entry.has_prefix() => {
                            let deadline = entry.last + inner.idle;
                            let now = Instant::now();
                            if now >= deadline {
                                break state.entry.take();
                            }
                            let (next, _) = inner
                                .wake
                                .wait_timeout(state, deadline - now)
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            state = next;
                        }
                        _ => {
                            state = inner
                                .wake
                                .wait(state)
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                        }
                    }
                }
            };
            drop_entry(dropped);
        });
    }

    #[cfg(test)]
    pub(super) fn covered(&self) -> Option<usize> {
        lock(&self.0.state)
            .entry
            .as_ref()
            .and_then(|entry| entry.prefix.as_ref())
            .map(|prefix| prefix.covered)
    }
}

fn prune(state: &mut State, now: Instant, idle: Duration) -> Option<Entry> {
    state
        .entry
        .as_ref()
        .is_some_and(|entry| now.duration_since(entry.last) >= idle)
        .then(|| state.entry.take())
        .flatten()
}

#[cfg(test)]
#[path = "codecache_tests.rs"]
mod tests;
