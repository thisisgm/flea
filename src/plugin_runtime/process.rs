use super::{protocol, session::Config, stop::Stop};
use crate::forkjail::POLLIN;
use crate::jsondoc::Json;
use crate::ui_logic_plugin_settings::wire::compact;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const PR_SET_PDEATHSIG: i32 = 1;
const SIGKILL: i32 = 9;
const TIMED_OUT: &str = "plugin timed out";
// Go CLIs such as rclone reserve >= 2 GiB of virtual address space at startup while keeping low RSS.
const ADDRESS_SPACE_BYTES: libc::rlim_t = 4 << 30;
const MAX_OPEN_FILES: libc::rlim_t = 256;
const POLLOUT: i16 = 0x4;
const P_PID: i32 = 1;
const WNOHANG: i32 = 1;
const WEXITED: i32 = 4;
const WNOWAIT: i32 = 0x0100_0000;
const EINTR: i32 = 4;

extern "C" {
    fn fcntl(fd: i32, command: i32, ...) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn prctl(option: i32, ...) -> i32;
    fn getppid() -> i32;
    fn waitid(kind: i32, id: u32, info: *mut std::ffi::c_void, options: i32) -> i32;
}

pub(super) struct Process {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
    bytes: Vec<u8>,
}

fn nonblocking(fd: RawFd) -> Result<(), String> {
    let flags = unsafe { fcntl(fd, F_GETFL) };
    if flags < 0 || unsafe { fcntl(fd, F_SETFL, flags | crate::oflags::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

fn address_space_limit(inherited_max: libc::rlim_t) -> libc::rlim_t {
    ADDRESS_SPACE_BYTES.min(inherited_max)
}

fn limit_address_space() -> io::Result<()> {
    let mut current = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `current` is a valid mutable `libc::rlimit` for the kernel to write into.
    if unsafe { libc::getrlimit(libc::RLIMIT_AS, &mut current) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let target = address_space_limit(current.rlim_max);
    let limits = libc::rlimit {
        rlim_cur: target,
        rlim_max: target,
    };
    // SAFETY: `limits` is a valid `libc::rlimit` with both bounds clamped to `current.rlim_max`.
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &limits) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Process {
    pub(super) fn start(config: &Config, stop: &Stop) -> Result<Self, String> {
        let deadline = Instant::now() + config.ready_timeout;
        let path = config.entry()?;
        let parent = std::process::id() as i32;
        let mut command = Command::new(path);
        crate::vulkan_env::restore(&mut command);
        command
            .current_dir(&config.folder)
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0);
        // SAFETY: The closure runs in the forked child before exec and calls only async-signal-safe syscalls (prctl, getppid, getrlimit, setrlimit).
        unsafe {
            command.pre_exec(move || {
                let files = libc::rlimit {
                    rlim_cur: MAX_OPEN_FILES,
                    rlim_max: MAX_OPEN_FILES,
                };
                if prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) != 0 || getppid() != parent {
                    return Err(io::Error::last_os_error());
                }
                limit_address_space()?;
                if libc::setrlimit(libc::RLIMIT_NOFILE, &files) != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let input = child.stdin.take().ok_or("missing plugin stdin")?;
        let output = child.stdout.take().ok_or("missing plugin stdout")?;
        let mut process = Self {
            child,
            input,
            output,
            bytes: Vec::new(),
        };
        nonblocking(process.input.as_raw_fd())?;
        nonblocking(process.output.as_raw_fd())?;
        let hello = |error: String| {
            if error == TIMED_OUT {
                protocol::HELLO_TIMEOUT.to_string()
            } else {
                error
            }
        };
        process
            .write(&config.hello, deadline, stop)
            .map_err(hello)?;
        protocol::ready(&process.read(deadline, stop).map_err(hello)?)?;
        Ok(process)
    }

    // Observes the exit without reaping, so the group id stays ours until Drop signals it.
    pub(super) fn exited(&mut self) -> bool {
        leader_exit(self.child.id(), WNOHANG).unwrap_or(true)
    }

    pub(super) fn id(&self) -> u32 {
        self.child.id()
    }

    pub(super) fn write(
        &mut self,
        value: &Json,
        deadline: Instant,
        stop: &Stop,
    ) -> Result<(), String> {
        let mut bytes = compact(value).into_bytes();
        if bytes.len() > protocol::MAX_MESSAGE {
            return Err("plugin request exceeds 64 KiB".into());
        }
        bytes.push(b'\n');
        let mut at = 0;
        while at < bytes.len() {
            check(deadline, stop)?;
            match self.input.write(&bytes[at..]) {
                Ok(0) => return Err("plugin closed stdin".into()),
                Ok(n) => at += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    stop.wait(self.input.as_raw_fd(), POLLOUT, deadline)
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }

    pub(super) fn read(&mut self, deadline: Instant, stop: &Stop) -> Result<Json, String> {
        loop {
            check(deadline, stop)?;
            if let Some(end) = self.bytes.iter().position(|b| *b == b'\n') {
                let line: Vec<_> = self.bytes.drain(..=end).collect();
                return protocol::parse(&line[..line.len() - 1]);
            }
            if self.bytes.len() > protocol::MAX_MESSAGE {
                return Err("plugin message exceeds 64 KiB".into());
            }
            let mut buffer = [0; 4096];
            match self.output.read(&mut buffer) {
                Ok(0) => return Err("plugin closed stdout".into()),
                Ok(n) => self.bytes.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    stop.wait(self.output.as_raw_fd(), POLLIN, deadline)
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

fn check(deadline: Instant, stop: &Stop) -> Result<(), String> {
    if stop.is_set() {
        return Err("plugin stopped".into());
    }
    if Instant::now() >= deadline {
        return Err(TIMED_OUT.into());
    }
    Ok(())
}

// Blocks until the unreaped leader exits; a stale wake is harmless because the owner looks again.
pub(super) fn wait_exit(pid: u32) {
    while leader_exit(pid, 0) == Some(false) {}
}

// Some(exited) for our unreaped child; WNOWAIT leaves it a zombie for Drop to reap.
fn leader_exit(pid: u32, hang: i32) -> Option<bool> {
    // Linux siginfo_t is 128 bytes; u64 supplies its required alignment.
    let mut info = [0u64; 16];
    // SAFETY: info holds the whole siginfo_t the call writes; pid names one child.
    let rc = unsafe {
        waitid(
            P_PID,
            pid,
            info.as_mut_ptr().cast(),
            WEXITED | WNOWAIT | hang,
        )
    };
    if rc == 0 {
        // Linux clears si_signo when WNOHANG finds no exit yet.
        return Some(info[0] != 0);
    }
    (std::io::Error::last_os_error().raw_os_error() == Some(EINTR)).then_some(false)
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.input.write_all(b"{\"op\":\"cancel\"}\n");
        // The leader is never reaped before this point, so its group id cannot be reused yet.
        if let Ok(leader) = i32::try_from(self.child.id()) {
            if leader > 1 {
                unsafe {
                    kill(-leader, SIGKILL);
                }
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
