use super::{iomount, Duration, PathBuf};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, LazyLock, Mutex,
    },
    time::Instant,
};

const PROBES_PER_KEY: usize = 2;
const PROBE_KEYS: usize = 32;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(in crate::backend) enum ProbeKey {
    Mount(PathBuf),
    Local(PathBuf),
    Isolated(PathBuf),
}

#[derive(Clone)]
pub(in crate::backend) struct Cancel {
    latest: Arc<AtomicU64>,
    order: u64,
}

impl Cancel {
    pub(super) fn new(latest: Arc<AtomicU64>, order: u64) -> Self {
        Self { latest, order }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.latest.load(Ordering::Acquire) > self.order
    }
}

type ProbeTable = Mutex<HashMap<ProbeKey, usize>>;
type StuckTable = Mutex<HashMap<ProbeKey, Instant>>;
#[cfg(test)]
pub(super) fn active_count(key: &ProbeKey) -> Option<usize> {
    key.probes().lock().ok()?.get(key).copied()
}

static LOCAL_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static REMOTE_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static STUCK_LOCAL: LazyLock<StuckTable> = LazyLock::new(|| Mutex::new(HashMap::new()));

impl ProbeKey {
    fn probes(&self) -> &'static ProbeTable {
        match self {
            Self::Mount(_) => &REMOTE_PROBES,
            Self::Local(_) | Self::Isolated(_) => &LOCAL_PROBES,
        }
    }

    pub(in crate::backend) fn is_stuck(&self) -> bool {
        match self {
            Self::Mount(path) => iomount::is_stuck(path, iomount::STUCK_TTL),
            Self::Local(_) | Self::Isolated(_) => STUCK_LOCAL.lock().is_ok_and(|stuck| {
                stuck
                    .get(self)
                    .is_some_and(|marked| marked.elapsed() < iomount::STUCK_TTL)
            }),
        }
    }

    fn mark_stuck(&self) {
        match self {
            Self::Mount(path) => iomount::mark_stuck(path),
            Self::Local(_) | Self::Isolated(_) => {
                if let Ok(mut stuck) = STUCK_LOCAL.lock() {
                    stuck.retain(|_, marked| marked.elapsed() < iomount::STUCK_TTL);
                    stuck.insert(self.clone(), Instant::now());
                }
            }
        }
    }
}

// A permit stays with the syscall after its waiter times out.
struct ProbePermit(ProbeKey);

impl ProbePermit {
    fn take(key: ProbeKey) -> Option<Self> {
        if key.is_stuck() {
            return None;
        }
        let mut probes = key.probes().lock().ok()?;
        if !probes.contains_key(&key) && probes.len() >= PROBE_KEYS {
            return None;
        }
        let active = probes.entry(key.clone()).or_default();
        if *active >= PROBES_PER_KEY {
            return None;
        }
        *active += 1;
        Some(Self(key))
    }
}

impl Drop for ProbePermit {
    fn drop(&mut self) {
        if let Ok(mut probes) = self.0.probes().lock()
            && let Some(active) = probes.get_mut(&self.0)
        {
            *active -= 1;
            if *active == 0 {
                probes.remove(&self.0);
            }
        }
    }
}

pub(in crate::backend) struct TimedOut;

enum ProbeMsg<T> {
    Progress,
    Done(Result<Option<T>, TimedOut>),
}

pub(in crate::backend) struct ActiveProbe {
    permit: ProbePermit,
    attribution: Arc<Mutex<Option<ProbeKey>>>,
    silence: Duration,
    expires: Instant,
    total_expires: Instant,
    cancel: Option<Cancel>,
    aborted: bool,
    beat: Box<dyn Fn() -> bool + Send>,
}

impl ActiveProbe {
    pub(in crate::backend) fn check_deadline(&self) -> Result<(), TimedOut> {
        if Instant::now() >= self.expires {
            return Err(TimedOut);
        }
        Ok(())
    }

    pub(super) fn was_aborted(&self) -> bool {
        self.aborted
    }

    // Reset the silence window whenever a slow-but-healthy server delivers another chunk,
    // bounded by slot superseding and the total wall-time limit.
    pub(in crate::backend) fn beat(&mut self) -> bool {
        let now = Instant::now();
        if self.cancel.as_ref().is_some_and(Cancel::is_cancelled) || now >= self.total_expires {
            self.aborted = true;
            return false;
        }
        self.expires = now + self.silence;
        if !(self.beat)() {
            self.aborted = true;
            return false;
        }
        true
    }

    pub(super) fn redirect(&mut self, key: ProbeKey) -> Result<bool, TimedOut> {
        self.check_deadline()?;
        let mut attribution = self.attribution.lock().map_err(|_| TimedOut)?;
        let active = attribution.as_mut().ok_or(TimedOut)?;
        self.check_deadline()?;
        if key != self.permit.0 {
            let Some(permit) = ProbePermit::take(key.clone()) else {
                return Ok(false);
            };
            self.permit = permit;
            *active = key;
        }
        Ok(true)
    }
}

fn seal_and_mark_stuck(attribution: &Mutex<Option<ProbeKey>>) {
    // Seal the current key so a late classifier cannot advance to another hop.
    if let Ok(mut active) = attribution.lock()
        && let Some(key) = active.take()
    {
        key.mark_stuck();
    }
}

pub(in crate::backend) fn bounded<T: Send + 'static>(
    key: ProbeKey,
    deadline: Duration,
    run: impl FnOnce(&mut ActiveProbe) -> Result<Option<T>, TimedOut> + Send + 'static,
) -> Option<T> {
    bounded_with(key, deadline, deadline.saturating_mul(3), None, run)
}

pub(super) fn bounded_with<T: Send + 'static>(
    key: ProbeKey,
    silence: Duration,
    total: Duration,
    cancel: Option<Cancel>,
    run: impl FnOnce(&mut ActiveProbe) -> Result<Option<T>, TimedOut> + Send + 'static,
) -> Option<T> {
    if cancel.as_ref().is_some_and(Cancel::is_cancelled) {
        return None;
    }
    let permit = ProbePermit::take(key.clone())?;
    let (send, receive) = mpsc::channel();
    let beat_send = send.clone();
    let start = Instant::now();
    let mut silence_expires = start + silence;
    let total_expires = start + total;
    let attribution = Arc::new(Mutex::new(Some(key)));
    let active = Arc::clone(&attribution);
    std::thread::Builder::new()
        .spawn(move || {
            let mut probe = ActiveProbe {
                permit,
                attribution: active,
                silence,
                expires: silence_expires,
                total_expires,
                cancel,
                aborted: false,
                beat: Box::new(move || beat_send.send(ProbeMsg::Progress).is_ok()),
            };
            let result = run(&mut probe);
            drop(probe);
            let _ = send.send(ProbeMsg::Done(result));
        })
        .ok()?;

    loop {
        let now = Instant::now();
        if now >= total_expires {
            return None;
        }
        let hit_silence = silence_expires <= total_expires;
        let next_limit = if hit_silence {
            silence_expires
        } else {
            total_expires
        };
        let wait = next_limit.saturating_duration_since(now);
        match receive.recv_timeout(wait) {
            Ok(ProbeMsg::Progress) => silence_expires = Instant::now() + silence,
            Ok(ProbeMsg::Done(Ok(value))) => return value,
            Ok(ProbeMsg::Done(Err(TimedOut))) => {
                seal_and_mark_stuck(&attribution);
                return None;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if hit_silence {
                    seal_and_mark_stuck(&attribution);
                }
                return None;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}
