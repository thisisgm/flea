//! Reports Trash changes and settled counts off the UI thread.
use async_channel::{Receiver, Sender};
use flea::ui_logic_trash_browser::monitor::{self, Count, SETTLE_MS, TIMEOUT_MS};
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

mod native;

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod tests;
#[cfg(test)]
use tests::controlled_into;
#[cfg(test)]
pub(super) use tests::{controlled, pane_watch, watch_input};

enum Refresh {
    Initial,
    Changed,
}

/// What the rail's Trash row hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Count(u64),
    /// A burst of changes settled: an open Trash re-reads, as TrashMonitor.changed drives TrashView.sourceChanged.
    Changed,
    /// A catalog key under trash.monitor; the count keeps its last value.
    Failed(&'static str),
}

/// A started watch and what it hears.
pub type Started = std::io::Result<(Monitor, Receiver<Heard>)>;

/// The running watch. Dropping it shuts down its source.
pub struct Monitor {
    source: Source,
}

enum Source {
    Native {
        _running: native::Running,
    },
    Gio(Child),
    #[cfg(test)]
    Test,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        if let Source::Gio(child) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn(argv: &[String], stdout: Stdio) -> std::io::Result<Child> {
    Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
}

// One count read with the oracle's 10 s ceiling; the reader thread keeps the wait off this one.
fn read_count(query: &[String]) -> (i32, bool, String) {
    let Ok(mut child) = spawn(query, Stdio::piped()) else {
        return (-1, false, String::new());
    };
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + Duration::from_millis(TIMEOUT_MS);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return (
                    status.code().unwrap_or(-1),
                    false,
                    reader.join().unwrap_or_default(),
                )
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return (-1, true, String::new());
            }
        }
    }
}

impl Monitor {
    #[cfg(test)]
    pub(crate) fn test_channel() -> (Self, Sender<Heard>, Receiver<Heard>) {
        let (heard, receiver) = async_channel::unbounded();
        (
            Self {
                source: Source::Test,
            },
            heard,
            receiver,
        )
    }

    /// Prefer the native watch, with the existing GIO commands as a setup fallback.
    pub fn start() -> Started {
        Self::with_fallback(native::start, Self::start_gio)
    }

    fn with_fallback(
        native: impl FnOnce() -> Started,
        fallback: impl FnOnce() -> Started,
    ) -> Started {
        native().or_else(|_| fallback())
    }

    fn start_gio() -> Started {
        let (heard, receiver) = async_channel::unbounded();
        Ok((Self::start_gio_into(Refresh::Initial, heard)?, receiver))
    }

    fn start_gio_into(initial: Refresh, heard: Sender<Heard>) -> std::io::Result<Self> {
        let pid = std::process::id();
        let watch = monitor::owned_command(pid, &monitor::WATCH);
        let query = monitor::owned_command(pid, &monitor::QUERY);
        Ok(Self::from_child_into(
            spawn(&watch, Stdio::piped())?,
            query,
            initial,
            heard,
        ))
    }

    /// Any watch whose stdout lines are changes and any query that prints `trash::item-count: N`.
    pub fn start_with(watch: Vec<String>, query: Vec<String>) -> Started {
        Ok(Self::from_child(spawn(&watch, Stdio::piped())?, query))
    }

    fn from_child(child: Child, query: Vec<String>) -> (Self, Receiver<Heard>) {
        let (heard, receiver) = async_channel::unbounded();
        (
            Self::from_child_into(child, query, Refresh::Initial, heard),
            receiver,
        )
    }

    fn from_child_into(
        mut child: Child,
        query: Vec<String>,
        initial: Refresh,
        heard: Sender<Heard>,
    ) -> Self {
        let lines = child.stdout.take().expect("piped stdout");
        let (changes, changed) = mpsc::channel();
        let _ = changes.send(initial);
        std::thread::spawn(move || {
            for _ in BufReader::new(lines).lines().map_while(Result::ok) {
                if changes.send(Refresh::Changed).is_err() {
                    return;
                }
            }
        });
        std::thread::spawn(move || run(changed, query, heard));
        Self {
            source: Source::Gio(child),
        }
    }
}

// A burst settles SETTLE_MS, says it changed, then reads once; changes during a read run it once more and say so after.
fn run(changed: mpsc::Receiver<Refresh>, query: Vec<String>, heard: Sender<Heard>) {
    let mut count = Count::default();
    while let Ok(refresh) = changed.recv() {
        // The startup seed only reads the count; a source line in any burst also invalidates the pane.
        let mut dirty = matches!(refresh, Refresh::Changed);
        loop {
            match changed.recv_timeout(Duration::from_millis(SETTLE_MS)) {
                Ok(refresh) => dirty |= matches!(refresh, Refresh::Changed),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = heard.send_blocking(Heard::Failed("trash.monitor.watch_failed"));
                    return;
                }
            }
        }
        if dirty && heard.send_blocking(Heard::Changed).is_err() {
            return;
        }
        let (mut again, mut more) = (count.refresh(), false);
        while again {
            let (exit, timed_out, output) = read_count(&query);
            while changed.try_recv().is_ok() {
                count.refresh();
                more = true;
            }
            let read = count.finished(exit, timed_out, &output);
            let message = if read.failed {
                Heard::Failed("trash.monitor.count_failed")
            } else {
                Heard::Count(count.count)
            };
            if heard.send_blocking(message).is_err() {
                return;
            }
            again = read.again && count.refresh();
        }
        if more && heard.send_blocking(Heard::Changed).is_err() {
            return;
        }
    }
    let _ = heard.send_blocking(Heard::Failed("trash.monitor.watch_failed"));
}
