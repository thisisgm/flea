use super::localsendtext::strip_ansi;
use crate::backend::child::{wait_for_exit, Woke};
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdout, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(25);
const DRAIN: Duration = Duration::from_millis(250);
const MAX_LINE: usize = 4096;
const MAX_READS_PER_TURN: usize = 32;
const SIGINT: i32 = 2;
const SIGKILL: i32 = 9;
const ESRCH: i32 = 3;
const PR_SET_PDEATHSIG: i32 = 1;

unsafe extern "C" {
    fn getppid() -> i32;
    fn prctl(option: i32, ...) -> i32;
}

pub(super) fn spawn(program: &str, default_port: u16, args: &[String]) -> io::Result<Child> {
    let mut command = crate::backend::locale::command(flea::bytename::view(program).as_os_str());
    command
        .args(flea::bytename::args(args))
        // LOCALSEND_PORT pins the probed default over config.toml, while clap gives an explicit --port precedence.
        .env("LOCALSEND_PORT", default_port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let parent = std::process::id() as i32;
    // SAFETY: The post-fork closure uses only the async-signal-safe prctl and getppid syscalls, with no allocations or locks.
    unsafe {
        command.pre_exec(move || {
            if prctl(PR_SET_PDEATHSIG, SIGKILL as usize, 0usize, 0usize, 0usize) < 0 {
                return Err(io::Error::last_os_error());
            }
            // The parent can die before prctl arms the signal, so reject an already reparented child.
            if getppid() != parent {
                return Err(io::Error::from_raw_os_error(ESRCH));
            }
            Ok(())
        });
    }
    command.spawn()
}

#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
    oversized: bool,
}

impl Lines {
    fn finish_line(&mut self, emit: &mut impl FnMut(&str)) {
        let line = self.pending.strip_suffix(b"\r").unwrap_or(&self.pending);
        if !self.oversized && !line.is_empty() && line.len() <= MAX_LINE {
            emit(&strip_ansi(&String::from_utf8_lossy(line)));
        }
        self.pending.clear();
        self.oversized = false;
    }

    fn drain(&mut self, pipe: &mut impl Read, emit: &mut impl FnMut(&str)) -> io::Result<bool> {
        let mut buffer = [0; 8192];
        // Bound each read turn so a noisy stdout cannot starve stderr, cancellation or timers.
        for _ in 0..MAX_READS_PER_TURN {
            match pipe.read(&mut buffer) {
                Ok(0) => {
                    self.finish_line(emit);
                    return Ok(true);
                }
                Ok(count) => {
                    // Allow one extra byte for the CR in a CRLF delimiter.
                    for &byte in &buffer[..count] {
                        if byte == b'\n' {
                            self.finish_line(emit);
                        } else if self.pending.len() > MAX_LINE {
                            self.oversized = true;
                        } else {
                            self.pending.push(byte);
                        }
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(false)
    }
}

pub(super) struct Cli {
    child: Option<Child>,
    stdout: ChildStdout,
    stderr: ChildStderr,
    output: Lines,
    errors: Lines,
    pub error: Option<String>,
}

impl Cli {
    pub fn start(program: &str, default_port: u16, args: &[String]) -> Result<Self, String> {
        let mut child = spawn(program, default_port, args).map_err(|err| {
            format!(
                "LocalSend could not start: {}.",
                crate::error::io_message(&err)
            )
        })?;
        let pipes = child
            .stdout
            .take()
            .ok_or_else(|| "LocalSend stdout pipe is missing.".to_owned())
            .and_then(|stdout| {
                child
                    .stderr
                    .take()
                    .map(|stderr| (stdout, stderr))
                    .ok_or_else(|| "LocalSend stderr pipe is missing.".to_owned())
            });
        let (stdout, stderr) = match pipes {
            Ok(pipes) => pipes,
            Err(err) => {
                stop_child(child);
                return Err(err);
            }
        };
        let cli = Self {
            stdout,
            stderr,
            child: Some(child),
            output: Lines::default(),
            errors: Lines::default(),
            error: None,
        };
        crate::backend::nearbytool::nonblocking(&cli.stdout)
            .and_then(|()| crate::backend::nearbytool::nonblocking(&cli.stderr))
            .map_err(output_error)?;
        Ok(cli)
    }

    fn drain(&mut self, read: &mut impl FnMut(&str)) -> Result<bool, String> {
        let stdout = self.output.drain(&mut self.stdout, read);
        let stderr = self.errors.drain(&mut self.stderr, &mut |line| {
            if let Some(error) = super::localsendtext::error(line) {
                self.error.get_or_insert_with(|| error.to_owned());
            }
        });
        Ok(stdout.map_err(output_error)? && stderr.map_err(output_error)?)
    }

    pub fn poll(&mut self, mut read: impl FnMut(&str)) -> Result<Option<ExitStatus>, String> {
        self.drain(&mut read)?;
        let Some(child) = self.child.as_ref() else {
            return Ok(None);
        };
        match wait_for_exit(child, Instant::now() + POLL) {
            Woke::Deadline => Ok(None),
            Woke::Failed(err) => Err(output_error(err)),
            Woke::Exited => {
                // Drain output written right before exit. Keep the group leader unreaped until cleanup.
                let deadline = Instant::now() + DRAIN;
                while !self.drain(&mut read)? && Instant::now() < deadline {
                    std::thread::sleep(POLL);
                }
                self.reap().map(Some).map_err(output_error)
            }
        }
    }

    pub fn interrupt(&mut self) {
        if let Some(child) = self.child.as_ref() {
            let _ = crate::procsignal::signal_group(child.id() as i32, SIGINT);
            let drain = DRAIN;
            #[cfg(test)]
            let drain = match INTERRUPT_OBSERVER.take() {
                Some((timeout, observe)) => {
                    observe();
                    timeout
                }
                None => drain,
            };
            let _ = wait_for_exit(child, Instant::now() + drain);
            self.stop();
        }
    }

    fn stop(&mut self) {
        if let Some(child) = self.child.take() {
            stop_child(child);
        }
    }

    fn reap(&mut self) -> io::Result<ExitStatus> {
        let Some(mut child) = self.child.take() else {
            return Err(io::Error::other("LocalSend child already reaped"));
        };
        kill_group(&child);
        child.wait()
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        self.stop();
    }
}

fn stop_child(mut child: Child) {
    kill_group(&child);
    if matches!(wait_for_exit(&child, Instant::now() + DRAIN), Woke::Exited) {
        let _ = child.wait();
    } else {
        // Uninterruptible I/O can delay SIGKILL. Reap without holding the caller.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

fn kill_group(child: &Child) {
    let _ = crate::procsignal::signal_group(child.id() as i32, SIGKILL);
}

fn output_error(err: io::Error) -> String {
    format!(
        "LocalSend output could not be read: {}.",
        crate::error::io_message(&err)
    )
}

#[cfg(test)]
type InterruptObserver = (Duration, Box<dyn FnOnce()>);

#[cfg(test)]
thread_local! {
    static INTERRUPT_OBSERVER: std::cell::Cell<Option<InterruptObserver>> = const { std::cell::Cell::new(None) };
}

// Release the fixture's read after SIGINT and allow extra scheduling time for its trap.
#[cfg(test)]
pub(super) fn observe_interrupt(drain: Duration, observer: impl FnOnce() + 'static) {
    INTERRUPT_OBSERVER.set(Some((drain, Box::new(observer))));
}

#[cfg(test)]
mod tests {
    use super::{Lines, MAX_LINE};

    #[test]
    fn crlf_trims_one_trailing_carriage_return() {
        let mut input =
            &b"\x1b[36mD\x1b[0m Phone (203.0.113.9)\r\nS Phone: Declined\r\r\nx\ry\ntail"[..];
        let mut output = Vec::new();
        assert!(Lines::default()
            .drain(&mut input, &mut |line| output.push(line.to_owned()))
            .unwrap());
        assert_eq!(
            output,
            [
                "D Phone (203.0.113.9)",
                "S Phone: Declined\r",
                "x\ry",
                "tail"
            ]
        );
    }

    #[test]
    fn crlf_keeps_the_payload_limit() {
        let payload = "x".repeat(MAX_LINE);
        let input = format!("{payload}\r\n{payload}x\r\n");
        let mut output = Vec::new();
        assert!(Lines::default()
            .drain(&mut input.as_bytes(), &mut |line| output
                .push(line.to_owned()))
            .unwrap());
        assert_eq!(output, [payload]);
    }
}
