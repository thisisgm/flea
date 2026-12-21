//! Combines filesystem, portal appearance and shutdown signals for the presentation worker.
pub(super) use crate::dirwake::DirWatch;
use async_channel::{Receiver, RecvError, Sender};
use async_io::Timer;
use futures_lite::future;
use std::{
    io,
    time::{Duration, Instant},
};

pub(super) enum Signal {
    Filesystem,
    Poll,
    Portal(flea::desktop_theme::PortalAppearance),
    Stop,
}

pub(super) fn receive(
    signals: &Receiver<Signal>,
    until: Instant,
) -> Result<Option<Signal>, RecvError> {
    future::block_on(future::or(
        async { signals.recv().await.map(Some) },
        async {
            Timer::at(until).await;
            Ok(None)
        },
    ))
}

// Returns whether a filesystem event arrived, or None once the service stops.
pub(super) fn waited(
    signals: &Receiver<Signal>,
    pause: Duration,
    until_wake: bool,
    portal: &mut Option<flea::desktop_theme::PortalAppearance>,
) -> Option<bool> {
    let until = Instant::now() + pause;
    let mut event = false;
    loop {
        match receive(signals, until) {
            Ok(Some(Signal::Filesystem)) if until_wake => return Some(true),
            Ok(Some(Signal::Filesystem)) => event = true,
            Ok(Some(Signal::Poll)) if until_wake => return Some(false),
            Ok(Some(Signal::Poll)) => {}
            Ok(Some(Signal::Portal(next))) => {
                *portal = Some(next);
                if until_wake {
                    return Some(false);
                }
            }
            Ok(None) => return Some(event),
            Ok(Some(Signal::Stop)) | Err(_) => return None,
        }
    }
}

// On a healthy watch, only file changes, portal updates and stop end the idle wait.
pub(super) fn wait_for_change(
    signals: &Receiver<Signal>,
    portal: &mut Option<flea::desktop_theme::PortalAppearance>,
) -> Option<bool> {
    match signals.recv_blocking() {
        Ok(Signal::Filesystem) => Some(true),
        Ok(Signal::Poll) => Some(false),
        Ok(Signal::Portal(next)) => {
            *portal = Some(next);
            Some(false)
        }
        Ok(Signal::Stop) | Err(_) => None,
    }
}

pub(super) fn start(
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: Sender<Signal>,
) -> io::Result<crate::dirwake::DirWake> {
    crate::dirwake::start_events("presentation", dirs, tick, move |event| {
        let signal = if event {
            Signal::Filesystem
        } else {
            Signal::Poll
        };
        wake.try_send(signal).is_ok()
    })
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
