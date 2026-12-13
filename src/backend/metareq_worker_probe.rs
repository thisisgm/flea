use super::{iomount, Duration, PathBuf};
use std::{
    collections::HashMap,
    sync::{mpsc, Arc, LazyLock, Mutex},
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
        if let Ok(mut probes) = self.0.probes().lock() {
            if let Some(active) = probes.get_mut(&self.0) {
                *active -= 1;
                if *active == 0 {
                    probes.remove(&self.0);
                }
            }
        }
    }
}

pub(in crate::backend) struct TimedOut;

pub(in crate::backend) struct ActiveProbe {
    permit: ProbePermit,
    attribution: Arc<Mutex<Option<ProbeKey>>>,
    expires: Instant,
}

impl ActiveProbe {
    pub(in crate::backend) fn check_deadline(&self) -> Result<(), TimedOut> {
        if Instant::now() >= self.expires {
            return Err(TimedOut);
        }
        Ok(())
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

pub(in crate::backend) fn bounded<T: Send + 'static>(
    key: ProbeKey,
    deadline: Duration,
    run: impl FnOnce(&mut ActiveProbe) -> Result<Option<T>, TimedOut> + Send + 'static,
) -> Option<T> {
    let permit = ProbePermit::take(key.clone())?;
    let (send, receive) = mpsc::channel();
    let expires = Instant::now() + deadline;
    let attribution = Arc::new(Mutex::new(Some(key)));
    let active = Arc::clone(&attribution);
    std::thread::Builder::new()
        .spawn(move || {
            let mut probe = ActiveProbe {
                permit,
                attribution: active,
                expires,
            };
            let result = run(&mut probe);
            drop(probe);
            let _ = send.send(result);
        })
        .ok()?;

    match receive.recv_timeout(expires.saturating_duration_since(Instant::now())) {
        Ok(Ok(value)) => value,
        Ok(Err(TimedOut)) | Err(mpsc::RecvTimeoutError::Timeout) => {
            // Seal the current key so a late classifier cannot advance to another hop.
            if let Ok(mut active) = attribution.lock() {
                if let Some(key) = active.take() {
                    key.mark_stuck();
                }
            }
            None
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
    }
}
