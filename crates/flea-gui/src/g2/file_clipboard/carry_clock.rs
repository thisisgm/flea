use std::time::Duration;

pub(super) trait CarryClock {
    fn since_epoch(&self) -> Duration;

    fn now(&self) -> u128 {
        self.since_epoch().as_millis()
    }
}

#[cfg(not(test))]
pub(super) type Clock = SystemClock;

#[cfg(not(test))]
#[derive(Clone, Default)]
pub(super) struct SystemClock;

#[cfg(not(test))]
impl CarryClock for SystemClock {
    fn since_epoch(&self) -> Duration {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
    }
}

#[cfg(test)]
pub(super) type Clock = ManualClock;

#[cfg(test)]
#[derive(Clone, Default)]
pub(super) struct ManualClock(std::sync::Arc<std::sync::atomic::AtomicU64>);

#[cfg(test)]
impl ManualClock {
    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(
            by.as_millis().try_into().unwrap(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

#[cfg(test)]
impl CarryClock for ManualClock {
    fn since_epoch(&self) -> Duration {
        Duration::from_millis(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
}
