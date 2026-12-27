use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

pub(in crate::backend) type ReadTask = Box<dyn FnOnce() + Send>;
pub(in crate::backend) type ReadLaunch<'a> =
    &'a mut dyn FnMut(Arc<Delivery>, ReadTask) -> Result<(), ReadLaunchError>;

pub(in crate::backend) enum ReadLaunchError {
    Full,
    Unavailable,
}

pub(in crate::backend) fn read_busy(where_: &str, path: &Path) -> FleaError {
    crate::backend::opsreq::op_err(
        where_,
        &path.exact_text(),
        "Other file checks are still waiting. Try again.",
    )
}

const QUEUED: u8 = 0;
const PENDING: u8 = 1;
const DELIVERED: u8 = 2;
const ABANDONED: u8 = 3;

// A queued read starts only while its caller waits. After it starts, delivery and abandonment race once.
pub(in crate::backend) struct Delivery(AtomicU8);

impl Delivery {
    pub(in crate::backend) fn new() -> Self {
        Self(AtomicU8::new(PENDING))
    }

    pub(in crate::backend) fn queued() -> Self {
        Self(AtomicU8::new(QUEUED))
    }

    pub(in crate::backend) fn is_live(&self) -> bool {
        matches!(self.0.load(Ordering::Acquire), QUEUED | PENDING)
    }

    pub(in crate::backend) fn is_abandoned(&self) -> bool {
        self.0.load(Ordering::Acquire) == ABANDONED
    }

    pub(in crate::backend) fn begin(&self) -> bool {
        self.change(QUEUED, PENDING)
    }

    pub(in crate::backend) fn worker_claim(&self) -> bool {
        self.change(PENDING, DELIVERED)
    }

    pub(in crate::backend) fn abandon_queued(&self) -> bool {
        self.change(QUEUED, ABANDONED)
    }

    pub(in crate::backend) fn loop_abandon(&self) -> bool {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                matches!(state, QUEUED | PENDING).then_some(ABANDONED)
            })
            .is_ok()
    }

    fn change(&self, from: u8, to: u8) -> bool {
        self.0
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}
