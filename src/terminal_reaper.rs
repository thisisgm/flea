use crate::backend::child::{poll, PollFd};
use std::ffi::{c_int, c_long};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const POLLIN: i16 = 1;
const FALLBACK_MS: i32 = 50;
const EFD_CLOEXEC: c_int = 0o2000000;
const EFD_NONBLOCK: c_int = 0o4000;

unsafe extern "C" {
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
}

static REAPER: Mutex<Option<Arc<Reaper>>> = Mutex::new(None);

struct Reaper {
    wake: File,
    pending: Mutex<Vec<Child>>,
}

pub(super) fn spawn(command: &mut Command) -> io::Result<()> {
    let reaper = {
        let mut slot = REAPER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reaper) = slot.as_ref() {
            Arc::clone(reaper)
        } else {
            let reaper = Reaper::start().map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("Could not start the terminal reaper: {error}"),
                )
            })?;
            *slot = Some(Arc::clone(&reaper));
            reaper
        }
    };
    let child = command.spawn()?;
    reaper
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(child);
    // An eventfd at capacity already has a pending wake.
    let _ = (&reaper.wake).write_all(&1_u64.to_ne_bytes());
    Ok(())
}

impl Reaper {
    fn start() -> io::Result<Arc<Self>> {
        // SAFETY: eventfd takes scalar arguments and returns a new descriptor on success.
        let fd = unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let reaper = Arc::new(Self {
            // SAFETY: The successful eventfd call transferred ownership of fd to us.
            wake: unsafe { File::from_raw_fd(fd) },
            pending: Mutex::new(Vec::new()),
        });
        let worker = Arc::clone(&reaper);
        std::thread::Builder::new()
            .name("flea-terminal-reaper".into())
            .spawn(move || worker.run())?;
        Ok(reaper)
    }

    fn run(&self) {
        let mut children = Vec::new();
        let mut events = Vec::new();
        loop {
            children.extend(
                self.pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .drain(..)
                    .map(|child| (pidfd(&child), child)),
            );
            events.clear();
            events.push(watching(self.wake.as_raw_fd()));
            events.extend(
                children
                    .iter()
                    .map(|(fd, _)| watching(fd.as_ref().map_or(-1, AsRawFd::as_raw_fd))),
            );
            let timeout = if children.iter().any(|(fd, _)| fd.is_none()) {
                FALLBACK_MS
            } else {
                -1
            };
            // SAFETY: events is a writable array of pollfd values for the duration of the call.
            let ready = unsafe { poll(events.as_mut_ptr(), events.len(), timeout) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                // If poll itself fails, still check the owned children without spinning.
                std::thread::sleep(Duration::from_millis(FALLBACK_MS as u64));
            } else if events[0].revents & POLLIN != 0 {
                let _ = (&self.wake).read(&mut [0; 8]);
            }
            let mut child_events = events[1..].iter();
            children.retain_mut(|(fd, child)| {
                let event = child_events.next().expect("each child has a poll slot");
                if fd.is_some() && event.revents == 0 && ready >= 0 {
                    return true;
                }
                match child.try_wait() {
                    Ok(status) => status.is_none(),
                    Err(error) => error.kind() == io::ErrorKind::Interrupted,
                }
            });
        }
    }
}

fn watching(fd: c_int) -> PollFd {
    PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    }
}

#[cfg(any(
    target_arch = "x86_64",
    target_arch = "aarch64",
    target_arch = "riscv64"
))]
const SYS_PIDFD_OPEN: c_long = 434;

fn pidfd(child: &Child) -> Option<OwnedFd> {
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    ))]
    {
        // SAFETY: pidfd_open takes the owned child's PID and zero flags.
        let fd = unsafe { syscall(SYS_PIDFD_OPEN, child.id() as c_int, 0_u32) };
        // SAFETY: A nonnegative result is a new, owned, close-on-exec descriptor.
        (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as c_int) })
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )))]
    {
        let _ = child;
        None
    }
}
