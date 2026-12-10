//! Run exact ignored cases in a fresh harness process with a deadline.
use std::{
    io::Read,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// A deadlocked check never returns; this bounds the whole child, never a timing claim.
const WATCHDOG: Duration = Duration::from_secs(60);

/// How often the watchdog polls the child test process.
const CHILD_POLL: Duration = Duration::from_millis(50);

pub(super) fn run_child(name: &str, configure: impl FnOnce(&mut Command)) -> Result<(), String> {
    let exe = std::env::current_exe().expect("test binary path");
    let mut command = Command::new(exe);
    configure(&mut command);
    run_child_command(name, command)
}

pub(super) fn run_child_command(name: &str, mut command: Command) -> Result<(), String> {
    let mut child = command
        .args([
            "--exact",
            name,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the child test process");
    // Drained while the child runs, so a full pipe can never stall it into a false deadlock.
    let stdout = drain(child.stdout.take().expect("child stdout pipe"));
    let stderr = drain(child.stderr.take().expect("child stderr pipe"));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the child test process") {
            break Some(status);
        }
        if started.elapsed() >= WATCHDOG {
            child.kill().ok();
            child.wait().ok();
            break None;
        }
        thread::sleep(CHILD_POLL);
    };
    let stdout = stdout.join().expect("child stdout reader");
    let stderr = stderr.join().expect("child stderr reader");
    match status {
        None => Err(format!(
            "{name} was still running after {WATCHDOG:?} and was killed\n{stdout}\n{stderr}"
        )),
        Some(status) if status.success() && stdout.contains("test result: ok. 1 passed") => Ok(()),
        Some(status) => Err(format!("{name} failed with {status}\n{stdout}\n{stderr}")),
    }
}

/// Reads a child pipe to its end on its own thread.
fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).ok();
        String::from_utf8_lossy(&bytes).into_owned()
    })
}
