//! Published facts for rows with a recovery still out, shared by a listing's sorts and windows.
use super::slots::Refused;
use crate::backend::events::{Event, Sender};
use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

static NEXT: AtomicU64 = AtomicU64::new(0);

type Fact = Box<dyn Any + Send + Sync>;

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

    pub(super) fn missed<'a, T: Clone + Send + Sync + 'static>(
        &self,
        listing: &Recovery,
        fallbacks: impl Iterator<Item = &'a T>,
    ) {
        let id = *self
            .missed
            .get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed));
        let mut mounts = listing
            .mounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mount = mounts.entry(self.mount.clone()).or_default();
        for (row, fallback) in self.rows.iter().zip(fallbacks) {
            let fact = Box::new(fallback.clone());
            match mount.entry(row.clone()) {
                std::collections::btree_map::Entry::Occupied(mut found) => {
                    let row = found.get_mut();
                    row.passes.insert(id);
                    row.fact = fact;
                    row.fallback = true;
                }
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(Published {
                        passes: BTreeSet::from([id]),
                        fact,
                        fallback: true,
                    });
                }
            }
        }
    }

    pub(super) fn answered<T: Clone + Send + Sync + 'static>(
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
                    published.fact = Box::new(fact.clone());
                    published.fallback = false;
                }
            }
        }
    }

    pub(super) fn needed(&self) -> bool {
        self.listing.upgrade().is_some_and(|listing| {
            let mounts = listing
                .mounts
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            mounts.get(&self.mount).is_some_and(|mount| {
                self.rows
                    .iter()
                    .any(|row| mount.get(row).is_some_and(|seen| seen.fallback))
            })
        })
    }

    pub(super) fn recovered<T: PartialEq + Send + Sync + 'static>(
        self: &Arc<Self>,
        values: Vec<Option<T>>,
    ) {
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

    fn differs<T: PartialEq + 'static>(
        &self,
        listing: &Recovery,
        values: &[Option<T>],
        claim: bool,
    ) -> bool {
        let mut mounts = listing
            .mounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let changed = mounts.get(&self.mount).is_some_and(|mount| {
            self.rows.iter().zip(values).any(|(row, value)| {
                let published = mount
                    .get(row)
                    .and_then(|seen| seen.fact.downcast_ref::<T>());
                published
                    .zip(value.as_ref())
                    .is_some_and(|(seen, value)| seen != value)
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
