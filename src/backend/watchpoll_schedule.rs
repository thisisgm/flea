use super::{
    poll_round, Classify, Event, Folder, PathWatch, Poller, Sender, Stat, Watched, Wedged,
    STAT_TIMEOUT_SECS,
};
use crate::backend::{
    child::PollFd,
    wake::{self, Counter},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use flea::mount_table::MountWatch as KernelMountWatch;

const POLLIN: i16 = 0x001;
// poll takes whole milliseconds, so round the remaining duration up.
const NANOS_PER_MILLISECOND: u128 = 1_000_000;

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

impl Poller {
    pub fn set(&self, path: PathBuf) {
        self.set_open(path, false);
    }

    // An already-polled root keeps its sample across the first contents publication.
    pub(in crate::backend) fn follow(&self, path: PathBuf) {
        self.set_open(path, true);
    }

    fn set_open(&self, path: PathBuf, keep_same: bool) {
        self.startup.change(|state| {
            if keep_same && state.open.as_ref().is_some_and(|folder| {
                folder.state.lock().unwrap_or_else(|p| p.into_inner()).0 == path
            }) {
                return false;
            }
            if let Some(previous) = state.open.replace(Folder::new(path)) {
                previous.close();
                state.retired.extend(previous.recheck());
            }
            true
        });
    }

    // The open folder already reported a kernel change. Rebase its fallback poll off-loop.
    pub(in crate::backend) fn rebase(&self, path: &Path) {
        if let Some(schedule) = self.startup.get() {
            schedule.change(|state| {
                let Some(folder) = state.open.as_ref() else { return false };
                let mut held = folder.state.lock().unwrap_or_else(|p| p.into_inner());
                if held.0 != path || held.1 == 0 {
                    return false;
                }
                // Retire any in-flight probe along with the old baseline.
                held.0.clear();
                drop(held);
                let previous = state.open.replace(Folder::new(path.to_path_buf())).unwrap();
                state.retired.extend(previous.recheck());
                true
            });
        }
    }
}

#[derive(Default)]
pub(super) struct MountWatch {
    kernel: KernelMountWatch,
    #[cfg(test)]
    test_signal: Option<std::sync::Arc<Counter>>,
}

impl MountWatch {
    #[cfg(test)]
    pub(super) fn simulated(signal: std::sync::Arc<Counter>) -> Self {
        Self {
            kernel: KernelMountWatch::default(),
            test_signal: Some(signal),
        }
    }

    fn descriptor(&mut self) -> (PollFd, bool) {
        #[cfg(test)]
        if let Some(signal) = &self.test_signal {
            return (wake::watch(signal.fd()), false);
        }
        let (fd, renewed) = self.kernel.descriptor();
        // Mount changes signal POLLPRI | POLLERR. Including always-ready POLLIN would spin.
        (
            PollFd {
                fd,
                events: KernelMountWatch::EVENTS,
                revents: 0,
            },
            renewed,
        )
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
        self.kernel.changed(events)
    }
}

fn poll_timeout(renewed: bool, timed: bool, interval: Duration) -> i32 {
    // Recheck immediately on reopen because changes while the descriptor was closed are missed.
    if renewed {
        0
    } else if timed {
        i32::try_from(interval.as_nanos().div_ceil(NANOS_PER_MILLISECOND)).unwrap_or(i32::MAX)
    } else {
        -1
    }
}

fn wait(
    schedule: &Schedule,
    mounts: &mut MountWatch,
    paths: &[Arc<PathWatch>],
    active: bool,
    interval: Duration,
) -> bool {
    let Some(wake) = &schedule.wake else {
        // Without an eventfd, the condvar falls back to rechecking each interval.
        let state = schedule.state.lock().unwrap_or_else(|p| p.into_inner());
        let _wait = schedule
            .fallback
            .wait_timeout_while(state, interval, |state| !state.changed && !state.stopped);
        return true;
    };
    let (mount_fd, renewed) = mounts.descriptor();
    let missing_mounts = mount_fd.fd < 0;
    let mut fds = vec![wake::watch(wake.fd()), mount_fd];
    fds.extend(paths.iter().map(|path| wake::watch(path.fd())));
    let start = Instant::now();
    loop {
        let left = interval.saturating_sub(start.elapsed());
        let timeout = poll_timeout(renewed, active || missing_mounts, left);
        let ready = wake::wait(&mut fds, timeout);
        let registration = fds[0].revents & POLLIN != 0;
        if registration {
            wake.clear();
        }
        let topology = mounts.changed(fds[1].revents);
        let replaced = paths
            .iter()
            .zip(&fds[2..])
            .any(|(path, fd)| path.changed(fd.revents));
        if renewed || topology || replaced {
            return true;
        }
        if registration || !ready || ((active || missing_mounts) && start.elapsed() >= interval) {
            return missing_mounts;
        }
    }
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
    let mut paths = Vec::new();
    loop {
        let recheck = wait(schedule, &mut mounts, &paths, active, interval);
        let mut state = schedule.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.stopped {
            return;
        }
        let folders = state.folders();
        let retired = std::mem::take(&mut state.retired);
        state.changed = false;
        #[cfg(test)]
        let settled = state.settled.take();
        drop(state);
        drop(retired);
        if recheck {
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
        paths = folders
            .iter()
            .filter_map(|folder| {
                folder
                    .locality
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .watch
                    .clone()
            })
            .collect();
        #[cfg(test)]
        if let Some(settled) = settled {
            let _ = settled.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mountinfo_watches_priority_events_and_rechecks_on_reopen() {
        let mut mounts = MountWatch::default();
        let interval = Duration::from_secs(2);
        let (fd, renewed) = mounts.descriptor();
        assert!(fd.fd >= 0 && renewed);
        assert_eq!(fd.events, libc::POLLPRI | libc::POLLERR);
        assert_eq!(poll_timeout(renewed, false, interval), 0);
        assert!(!mounts.changed(libc::POLLIN));
        for event in [libc::POLLPRI, libc::POLLERR] {
            assert!(mounts.changed(event));
            let (_, renewed) = mounts.descriptor();
            assert_eq!(poll_timeout(renewed, false, interval), -1);
        }
        for event in [libc::POLLHUP, libc::POLLNVAL] {
            assert!(mounts.changed(event));
            let (fd, renewed) = mounts.descriptor();
            assert!(fd.fd >= 0 && renewed);
            assert_eq!(poll_timeout(renewed, false, interval), 0);
        }
    }
}
