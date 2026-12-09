// The search execution thread runs one partition while idle helpers run the others.
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;
use std::time::Duration;

pub(super) const MAX_THREADS: usize = 4;
const IDLE_TIMEOUT: Duration = Duration::from_secs(2);

type Task<'a> = Box<dyn FnOnce() + Send + 'a>;

#[derive(Default)]
struct State {
    jobs: Vec<Task<'static>>,
    pending: usize,
    live: usize,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    done: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Pool {
    dispatch: Mutex<()>,
    shared: Arc<Shared>,
    idle_timeout: Duration,
}

static POOL: LazyLock<Pool> = LazyLock::new(|| Pool::new(IDLE_TIMEOUT));

pub(super) fn run<F, R>(jobs: impl ExactSizeIterator<Item = F>) -> Vec<R>
where
    F: FnOnce() -> R + Send,
    R: Send,
{
    POOL.run(jobs)
}

impl Pool {
    fn new(idle_timeout: Duration) -> Self {
        Self {
            dispatch: Mutex::new(()),
            shared: Arc::new(Shared::default()),
            idle_timeout,
        }
    }

    fn run<F, R>(&self, mut jobs: impl ExactSizeIterator<Item = F>) -> Vec<R>
    where
        F: FnOnce() -> R + Send,
        R: Send,
    {
        if jobs.len() <= 1 {
            return jobs.map(|job| job()).collect();
        }
        // An overlapping caller can keep working without waiting for this batch.
        let dispatch = match self.dispatch.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return jobs.map(|job| job()).collect(),
        };
        let Some(first) = jobs.next() else {
            return Vec::new();
        };
        let mut outputs = Vec::with_capacity(jobs.len());
        outputs.resize_with(jobs.len(), || None);
        let tasks: Vec<Task<'_>> = jobs
            .zip(&mut outputs)
            .map(|(job, output)| -> Task<'_> {
                Box::new(move || *output = Some(catch_unwind(AssertUnwindSafe(job))))
            })
            .collect();

        let batch = Batch(&self.shared);
        let mut state = self.shared.lock();
        let helpers = tasks.len().min(MAX_THREADS - 1);
        while state.live < helpers {
            let shared = Arc::clone(&self.shared);
            let idle_timeout = self.idle_timeout;
            if thread::Builder::new()
                .name("flea-query".into())
                .spawn(move || work(&shared, idle_timeout))
                .is_err()
            {
                break;
            }
            state.live += 1;
        }
        if state.live == 0 {
            drop(state);
            for task in tasks {
                task();
            }
        } else {
            state.pending = tasks.len();
            // SAFETY: Each task owns a distinct borrowed result slot and a Send closure.
            // Batch waits on every exit path until each closure has run and been consumed.
            // The dispatch lock prevents another batch from sharing that completion count.
            state.jobs = unsafe { std::mem::transmute::<Vec<Task<'_>>, Vec<Task<'static>>>(tasks) };
            self.shared.ready.notify_all();
            drop(state);
        }

        let result = catch_unwind(AssertUnwindSafe(first));
        drop(batch);
        drop(dispatch);
        std::iter::once(result)
            .chain(outputs.into_iter().map(|slot| {
                slot.unwrap_or_else(|| unreachable!("finished query job must have a result"))
            }))
            .map(|result| result.unwrap_or_else(|panic| resume_unwind(panic)))
            .collect()
    }
}

fn work(shared: &Shared, idle_timeout: Duration) {
    let mut state = shared.lock();
    loop {
        let (ready, timeout) = shared
            .ready
            .wait_timeout_while(state, idle_timeout, |state| state.jobs.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        state = ready;
        if let Some(task) = state.jobs.pop() {
            drop(state);
            task();
            state = shared.lock();
            state.pending -= 1;
            if state.pending == 0 {
                shared.done.notify_one();
            }
        } else if timeout.timed_out() {
            state.live -= 1;
            #[cfg(test)]
            shared.done.notify_all();
            return;
        }
    }
}

struct Batch<'a>(&'a Shared);

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        let state = self.0.lock();
        drop(
            self.0
                .done
                .wait_while(state, |state| state.pending != 0)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

#[cfg(test)]
#[path = "searchpool_tests.rs"]
mod tests;
