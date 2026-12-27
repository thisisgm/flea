//! Published facts for rows with a recovery still out, shared by a listing's sorts and windows.
use super::slots::Refused;
use crate::backend::events::{Event, Sender};
use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

// One pass marker per queued row, shared by all overlapping refusals.
const DEFERRED: u64 = 0;
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub(super) struct Fact {
    value: Box<dyn Any + Send + Sync>,
    equal: fn(&dyn Any, &dyn Any) -> bool,
}

impl Fact {
    pub(super) fn new<T: PartialEq + Send + Sync + 'static>(value: T) -> Self {
        Self {
            value: Box::new(value),
            equal: |a, b| a.downcast_ref::<T>() == b.downcast_ref::<T>(),
        }
    }

    fn differs(&self, other: &Self) -> bool {
        !(self.equal)(self.value.as_ref(), other.value.as_ref())
    }
}

#[derive(Debug)]
struct Published {
    passes: BTreeSet<u64>,
    fact: Fact,
    fallback: bool,
}

#[derive(Debug, Default)]
pub(in crate::backend) struct Recovery {
    mounts: Mutex<BTreeMap<PathBuf, BTreeMap<Row, Published>>>,
    pub(super) deferred: Mutex<BTreeMap<PathBuf, Refused>>,
}

// A viewport answering size and date does not itself repair an already published sort order.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Row(TypeId, PathBuf, bool);

impl Row {
    pub(super) fn new<T: 'static>(path: PathBuf, defer_links: bool) -> Self {
        Self(TypeId::of::<T>(), path, defer_links)
    }
}

pub(super) struct Pending {
    pub(super) listing: Weak<Recovery>,
    mount: PathBuf,
    pub(super) rows: Vec<Row>,
    events: Sender<Event>,
    missed: OnceLock<u64>,
}

impl Pending {
    pub(super) fn new(
        listing: &Arc<Recovery>,
        mount: PathBuf,
        rows: Vec<Row>,
        events: Sender<Event>,
    ) -> Self {
        Self {
            listing: Arc::downgrade(listing),
            mount,
            rows,
            events,
            missed: OnceLock::new(),
        }
    }

    pub(super) fn missed<'a, T: Clone + PartialEq + Send + Sync + 'static>(
        &self,
        listing: &Recovery,
        fallbacks: impl Iterator<Item = &'a T>,
    ) {
        let id = *self.missed.get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed));
        self.publish(listing, fallbacks, id);
    }

    pub(super) fn deferred<'a, T: Clone + PartialEq + Send + Sync + 'static>(
        &self,
        listing: &Recovery,
        fallbacks: impl Iterator<Item = &'a T>,
    ) {
        self.publish(listing, fallbacks, DEFERRED);
    }

    fn publish<'a, T: Clone + PartialEq + Send + Sync + 'static>(
        &self,
        listing: &Recovery,
        fallbacks: impl Iterator<Item = &'a T>,
        id: u64,
    ) {
        let mut mounts = listing.mounts.lock().unwrap_or_else(PoisonError::into_inner);
        let mount = mounts.entry(self.mount.clone()).or_default();
        for (row, fallback) in self.rows.iter().zip(fallbacks) {
            let fact = Fact::new(fallback.clone());
            match mount.entry(row.clone()) {
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    let published = entry.get_mut();
                    published.passes.insert(id);
                    published.fact = fact;
                    published.fallback = true;
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(Published {
                        passes: BTreeSet::from([id]),
                        fact,
                        fallback: true,
                    });
                }
            }
        }
    }

    pub(super) fn resume(&self, listing: &Recovery) -> Vec<bool> {
        let id = *self.missed.get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed));
        let mut mounts = listing.mounts.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(mount) = mounts.get_mut(&self.mount) else {
            return vec![false; self.rows.len()];
        };
        self.rows
            .iter()
            .map(|row| {
                let Some(published) = mount.get_mut(row) else {
                    return false;
                };
                if !published.passes.remove(&DEFERRED) {
                    return false;
                }
                if published.fallback {
                    published.passes.insert(id);
                    return true;
                }
                if published.passes.is_empty() {
                    mount.remove(row);
                }
                false
            })
            .collect()
    }

    pub(super) fn answered<T: Clone + PartialEq + Send + Sync + 'static>(
        &self,
        listing: &Recovery,
        rows: &[T],
    ) {
        let mut mounts = listing
            .mounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(mount) = mounts.get_mut(&self.mount) {
            for (row, fact) in self.rows.iter().zip(rows) {
                if let Some(published) = mount.get_mut(row) {
                    published.fact = Fact::new(fact.clone());
                    published.fallback = false;
                }
            }
        }
    }

    pub(super) fn recovered(self: &Arc<Self>, values: Vec<Option<Fact>>) {
        let Some(listing) = self.listing.upgrade() else {
            return;
        };
        if self.differs(&listing, &values, false) {
            let _ = self.events.send(Event::RowsRecovered(Notice {
                pass: Arc::clone(self),
                compare: Box::new(move |pass, listing| pass.differs(listing, &values, true)),
            }));
        }
    }

    fn differs(
        &self,
        listing: &Recovery,
        values: &[Option<Fact>],
        claim: bool,
    ) -> bool {
        let mut mounts = listing
            .mounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let changed = mounts.get(&self.mount).is_some_and(|mount| {
            self.rows.iter().zip(values).any(|(row, value)| {
                mount.get(row).zip(value.as_ref())
                    .is_some_and(|(seen, value)| seen.fact.differs(value))
            })
        });
        if changed && claim {
            // The refresh re-reads every pass of this listing for the mount. Another miss re-arms it.
            mounts.remove(&self.mount);
        }
        changed
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let Some((id, listing)) = self.missed.get().zip(self.listing.upgrade()) else {
            return;
        };
        let mut mounts = listing
            .mounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(mount) = mounts.get_mut(&self.mount) {
            for row in &self.rows {
                if let std::collections::btree_map::Entry::Occupied(mut pending) =
                    mount.entry(row.clone())
                {
                    pending.get_mut().passes.remove(id);
                    if pending.get().passes.is_empty() {
                        pending.remove();
                    }
                }
            }
            if mount.is_empty() {
                mounts.remove(&self.mount);
            }
        }
    }
}

type Compare = dyn Fn(&Pending, &Recovery) -> bool + Send;

pub(crate) struct Notice {
    pass: Arc<Pending>,
    compare: Box<Compare>,
}

impl Notice {
    pub(in crate::backend) fn claim(&self, current: Option<&Arc<Recovery>>) -> bool {
        current.is_some_and(|listing| {
            Weak::ptr_eq(&Arc::downgrade(listing), &self.pass.listing)
                && (self.compare)(&self.pass, listing)
        })
    }
}
