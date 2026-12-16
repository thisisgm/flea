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
    Wake,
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

// Waits up to `pause`, or only until a wake when `woken` ends it; false once the service stopped.
pub(super) fn waited(
    signals: &Receiver<Signal>,
    pause: Duration,
    woken: bool,
    portal: &mut Option<flea::desktop_theme::PortalAppearance>,
) -> bool {
    let until = Instant::now() + pause;
    loop {
        match receive(signals, until) {
            Ok(Some(Signal::Wake)) if woken => return true,
            Ok(Some(Signal::Wake)) => {}
            Ok(Some(Signal::Portal(next))) => {
                *portal = Some(next);
                if woken {
                    return true;
                }
            }
            Ok(None) => return true,
            Ok(Some(Signal::Stop)) | Err(_) => return false,
        }
    }
}

// On a healthy watch, only file changes, portal updates and stop end the idle wait.
pub(super) fn wait_for_change(
    signals: &Receiver<Signal>,
    portal: &mut Option<flea::desktop_theme::PortalAppearance>,
) -> bool {
    match signals.recv_blocking() {
        Ok(Signal::Wake) => true,
        Ok(Signal::Portal(next)) => {
            *portal = Some(next);
            true
        }
        Ok(Signal::Stop) | Err(_) => false,
    }
}

pub(super) fn start(
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: Sender<Signal>,
) -> io::Result<crate::dirwake::DirWake> {
    crate::dirwake::start("presentation", dirs, tick, move || {
        wake.try_send(Signal::Wake).is_ok()
    })
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
