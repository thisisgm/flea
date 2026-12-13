use super::{poll_round, Classify, Event, Sender, Stat, Watched, Wedged, STAT_TIMEOUT_SECS};
use crate::backend::{
    child::PollFd,
    wake::{self, Counter},
};
use std::{
    fs::File,
    os::fd::AsRawFd,
    sync::{Condvar, Mutex},
    time::Duration,
};

const POLLIN: i16 = 0x001;
const POLLPRI: i16 = 0x002;
const POLLERR: i16 = 0x008;
const POLLHUP: i16 = 0x010;
const POLLNVAL: i16 = 0x020;

pub(super) struct Schedule {
    state: Mutex<Watched>,
    wake: Option<Counter>,
    fallback: Condvar,
}

impl Schedule {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::default(),
            wake: Counter::open().ok(),
            fallback: Condvar::new(),
        }
    }

    pub(super) fn change(&self, update: impl FnOnce(&mut Watched) -> bool) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if update(&mut state) {
            state.changed = true;
            if let Some(wake) = &self.wake {
                wake.ring();
            } else {
                self.fallback.notify_one();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct MountWatch {
    file: Option<File>,
    #[cfg(test)]
    test_signal: Option<std::sync::Arc<Counter>>,
}

impl MountWatch {
    #[cfg(test)]
    pub(super) fn simulated(signal: std::sync::Arc<Counter>) -> Self {
        Self {
            file: None,
            test_signal: Some(signal),
        }
    }

    fn descriptor(&mut self) -> (PollFd, bool) {
        #[cfg(test)]
        if let Some(signal) = &self.test_signal {
            return (wake::watch(signal.fd()), false);
        }
        let opened = self.file.is_none();
        if opened {
            self.file = File::open("/proc/self/mountinfo").ok();
        }
        let fd = PollFd {
            fd: self.file.as_ref().map_or(-1, AsRawFd::as_raw_fd),
            events: POLLPRI | POLLERR,
            revents: 0,
        };
        let renewed = opened && fd.fd >= 0;
        (fd, renewed)
    }

    fn changed(&mut self, events: i16) -> bool {
        #[cfg(test)]
        if let Some(signal) = &self.test_signal {
            if events & POLLIN != 0 {
                signal.clear();
                return true;
            }
            return false;
        }
        if events & (POLLNVAL | POLLHUP) != 0 {
            self.file = None;
            return true;
        }
        events & (POLLPRI | POLLERR) != 0
    }
}

fn wait(schedule: &Schedule, mounts: &mut MountWatch, active: bool, interval: Duration) -> bool {
    let Some(wake) = &schedule.wake else {
        let state = schedule.state.lock().unwrap_or_else(|p| p.into_inner());
        let _wait = schedule
            .fallback
            .wait_timeout_while(state, interval, |state| !state.changed && !state.stopped);
        return true;
    };
    let (mount_fd, renewed) = mounts.descriptor();
    let mut fds = [wake::watch(wake.fd()), mount_fd];
    let missing_mounts = fds[1].fd < 0;
    let timeout = if renewed {
        0
    } else if active || missing_mounts {
        i32::try_from(interval.as_millis()).unwrap_or(i32::MAX)
    } else {
        -1
    };
    wake::wait(&mut fds, timeout);
    if fds[0].revents & POLLIN != 0 {
        wake.clear();
    }
    let notified = mounts.changed(fds[1].revents);
    renewed || missing_mounts || notified
}

pub(super) fn run(
    schedule: &Schedule,
    classify: &Classify,
    stat: &Stat,
    interval: Duration,
    tx: &Sender<Event>,
    mut mounts: MountWatch,
) {
    let wedged = Wedged::default();
    let mut active = false;
    loop {
        let mount_changed = wait(schedule, &mut mounts, active, interval);
        let mut state = schedule.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.stopped {
            return;
        }
        let folders = state.folders();
        state.changed = false;
        #[cfg(test)]
        let settled = state.settled.take();
        drop(state);
        if mount_changed {
            for folder in &folders {
                folder.recheck();
            }
        }
        active = poll_round(
            &folders,
            &wedged,
            classify,
            stat,
            Duration::from_secs(STAT_TIMEOUT_SECS),
            tx,
        );
        #[cfg(test)]
        if let Some(settled) = settled {
            let _ = settled.send(());
        }
    }
}
