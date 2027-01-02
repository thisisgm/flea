// A cancel during bwrap startup needs --json-status-fd: it names the sandbox init so both die.
use std::num::NonZeroI32;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::raw::c_int;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SIGKILL: i32 = 9;
// pipe2 O_CLOEXEC, so a spawn from another thread mid-jail never inherits the status pipe.
const O_CLOEXEC: i32 = 0o2000000;
// fcntl F_SETFD, to clear CLOEXEC where dup2(fd, fd) would leave it set.
const F_SETFD: i32 = 2;
// A cancel before bwrap wrote the init pid waits this long for it, so the kill lands while bwrap can still prove ownership.
pub(crate) const STATUS_WAIT_MS: u64 = 200;
const STATUS_STEP_MS: u64 = 5;
// How long kill_tree waits for a killed pid to vanish; the cancel tests pin their promptness to this same bound.
pub(crate) const WAIT_GONE_SECS: u64 = 2;
const WAIT_GONE_STEP_MS: u64 = 10;
// The execute bits of st_mode; a launcher needs any one of them.
const ANY_EXECUTE_BIT: u32 = 0o111;
// Maximum bytes buffered from bwrap's --json-status-fd before ignoring further bytes; real payloads are ~20 bytes.
pub(crate) const STATUS_BUF_CAP: usize = 4096;

unsafe extern "C" {
    fn pipe2(fds: *mut i32, flags: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    fn dup2(oldfd: i32, newfd: i32) -> i32;
    fn close(fd: i32) -> i32;
    fn setpgid(pid: i32, pgid: i32) -> i32;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxPid {
    Pending,
    ExitedWithoutPid,
    Running(NonZeroI32),
}

pub struct AtomicSandboxPid(AtomicI32);

impl AtomicSandboxPid {
    const PENDING: i32 = -1;
    const EXITED_WITHOUT_PID: i32 = 0;

    pub(crate) fn pending() -> Self {
        Self(AtomicI32::new(Self::PENDING))
    }

    #[cfg(test)]
    pub(crate) fn empty_status() -> Self {
        Self(AtomicI32::new(Self::EXITED_WITHOUT_PID))
    }

    pub fn load(&self, order: Ordering) -> SandboxPid {
        match NonZeroI32::new(self.0.load(order)) {
            Some(pid) if pid.get() > 0 => SandboxPid::Running(pid),
            Some(_) => SandboxPid::Pending,
            None => SandboxPid::ExitedWithoutPid,
        }
    }

    fn set_running(&self, pid: NonZeroI32) {
        debug_assert!(pid.get() > 0);
        self.0.store(pid.get(), Ordering::SeqCst);
    }

    fn exited_without_pid(&self) {
        self.0.store(Self::EXITED_WITHOUT_PID, Ordering::SeqCst);
    }
}

pub struct Jailed {
    pub child: std::process::Child,
    pub sandbox_pid: Arc<AtomicSandboxPid>,
}

// Sample input: b"{\"child-pid\": 1234}\n" answers 1234; the tool never writes this pipe.
pub fn parse_child_pid(buf: &[u8]) -> Option<NonZeroI32> {
    let key = b"\"child-pid\"";
    for (at, window) in buf.windows(key.len()).enumerate() {
        if window != key {
            continue;
        }
        let rest = std::str::from_utf8(&buf[at + key.len()..]).ok()?;
        let number = rest.trim_start().strip_prefix(':')?.trim_start();
        let end = number.find(|c: char| !c.is_ascii_digit())?;
        if number[end..].trim_start().starts_with([',', '}'])
            && let Ok(pid) = number[..end].parse::<NonZeroI32>() {
                return Some(pid);
            }
    }
    None
}

// Sample /proc/<pid>/stat: "123 (bwrap) S 456 ..." so the ppid is the second field after the last ")".
fn ppid_of_stat(text: &str) -> Option<i32> {
    let after = text.rsplit_once(')')?.1;
    let mut fields = after.split_whitespace();
    fields.next()?;
    fields.next()?.parse::<i32>().ok()
}

fn stat_ppid(pid: i32) -> Option<i32> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    ppid_of_stat(&text)
}

// A forged child-pid must never be signalled, so a reported pid is killed only while its parent is this jail's own bwrap.
fn owned_by(pid: i32, bwrap: i32) -> bool {
    stat_ppid(pid) == Some(bwrap)
}

// SIGKILLs a reported sandbox pid only while its parent is still this jail's bwrap.
pub(crate) fn kill_sandbox(out: &AtomicSandboxPid, bwrap: i32) {
    kill_owned(out.load(Ordering::SeqCst), bwrap);
}

fn kill_owned(state: SandboxPid, bwrap: i32) -> Option<NonZeroI32> {
    let SandboxPid::Running(pid) = state else {
        return None;
    };
    if !owned_by(pid.get(), bwrap) {
        return None;
    }
    let _ = crate::procsignal::signal_process(pid.get(), SIGKILL);
    Some(pid)
}

fn drain_status(reader: &mut impl std::io::Read, out: &AtomicSandboxPid) -> usize {
    let mut buf = Vec::new();
    let mut peak = 0usize;
    let mut tmp = [0u8; 512];
    // EOF without a pid releases a cancel waiting for the init.
    let mut saw_pid = false;
    loop {
        match reader.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                if !saw_pid && buf.len() < STATUS_BUF_CAP {
                    let room = STATUS_BUF_CAP - buf.len();
                    buf.extend_from_slice(&tmp[..n.min(room)]);
                    peak = peak.max(buf.len());
                    if let Some(pid) = parse_child_pid(&buf) {
                        saw_pid = true;
                        out.set_running(pid);
                        buf.clear();
                        buf.shrink_to_fit();
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    if !saw_pid {
        out.exited_without_pid();
    }
    peak
}

fn status_reader(fd: OwnedFd, out: Arc<AtomicSandboxPid>) {
    let mut file = std::fs::File::from(fd);
    let _ = drain_status(&mut file, &out);
}

fn bwrap_at(full: &[String], nested: Option<&(usize, std::path::PathBuf)>) -> Option<usize> {
    let is_bwrap = |program: &str| {
        std::path::Path::new(program).file_name()
            == Some(std::ffi::OsStr::new(crate::backend::sandbox::BWRAP))
    };
    if is_bwrap(&full[0]) {
        Some(0)
    } else {
        nested.and_then(|(at, _)| is_bwrap(&full[*at]).then_some(*at))
    }
}

fn bwrap_has_status_fd(args: &[String]) -> bool {
    let before_sep = args.iter().position(|arg| arg == "--").unwrap_or(args.len());
    let expected = crate::backend::sandbox::STATUS_FD.to_string();
    args[..before_sep]
        .windows(2)
        .any(|pair| pair[0] == "--json-status-fd" && pair[1] == expected)
}

// Sample argv: ["prlimit","bwrap","--json-status-fd","7",...] with STATUS_FD open.
pub fn spawn_jailed(full: &[String], setup: impl FnOnce(&mut std::process::Command)) -> std::io::Result<Jailed> {
    spawn_watched(full, setup, |_| {})
}

// on_exit runs on the status thread at the pipe's EOF, which bwrap's exit causes a moment before the child can be reaped; the handle it gets is this jail's own sandbox_pid.
pub(crate) fn spawn_watched(
    full: &[String],
    setup: impl FnOnce(&mut std::process::Command),
    on_exit: impl FnOnce(&Arc<AtomicSandboxPid>) + Send + 'static,
) -> std::io::Result<Jailed> {
    if full.is_empty() {
        return Err(std::io::Error::other("empty jail argv"));
    }
    // An archive job's jail binds its folders by name, so each must still be the one the job was proven on.
    crate::backend::opsreq::destdir::proved::steady().map_err(std::io::Error::other)?;
    let launcher = launcher_path(&full[0])?;
    // Our prlimit wrappers attach limit values to their flags; the first non-option is the launcher.
    let nested = if std::path::Path::new(&full[0]).file_name()
        == Some(std::ffi::OsStr::new(crate::backend::sandbox::PRLIMIT)) {
        full.iter().enumerate().skip(1).find(|(_, arg)| !arg.starts_with('-'))
            .map(|(at, program)| launcher_path(program).map(|path| (at, path))).transpose()?
    } else { None };
    // Fail closed if a bwrap invocation omitted --json-status-fd, so STATUS_FD can never leak to a sandboxed child.
    if let Some(at) = bwrap_at(full, nested.as_ref())
        && full[at + 1..] != ["--version"]
        && !bwrap_has_status_fd(&full[at + 1..])
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "bwrap jail argv missing --json-status-fd",
        ));
    }
    let mut fds = [0, 0];
    if unsafe { pipe2(fds.as_mut_ptr(), O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    let read_raw = read_fd.as_raw_fd();
    let write_raw = write_fd.as_raw_fd();
    let status_fd = crate::backend::sandbox::STATUS_FD;
    let mut cmd = crate::backend::locale::command(launcher);
    if let Some((at, path)) = nested {
        cmd.args(flea::bytename::args(&full[1..at]))
            .arg(path)
            .args(flea::bytename::args(&full[at + 1..]));
    } else {
        cmd.args(flea::bytename::args(&full[1..]));
    }
    setup(&mut cmd);
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(move || {
            close(read_raw);
            if write_raw == status_fd {
                // dup2(fd, fd) leaves CLOEXEC set, so only this child clears it.
                if fcntl(status_fd, F_SETFD, 0 as c_int) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            } else {
                // dup2 clears CLOEXEC on the new fd, so only bwrap's status fd stays open past exec.
                if dup2(write_raw, status_fd) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                close(write_raw);
            }
            setpgid(0, 0);
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    drop(write_fd);
    let pid = Arc::new(AtomicSandboxPid::pending());
    let reader_pid = Arc::clone(&pid);
    // A reader that never starts leaves the child running, so it is killed here and the caller answers NotStarted.
    if std::thread::Builder::new()
        .name("flea-jail-status".to_string())
        .spawn(move || {
            status_reader(read_fd, Arc::clone(&reader_pid));
            on_exit(&reader_pid);
        })
        .is_err()
    {
        let mut jailed = Jailed { child, sandbox_pid: pid };
        kill_tree(&mut jailed);
        return Err(std::io::Error::other("the jail status reader could not start"));
    }
    Ok(Jailed { child, sandbox_pid: pid })
}

fn launcher_path(program: &str) -> std::io::Result<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let directories: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path)
                .filter(|directory| directory.is_absolute())
                .collect()
        })
        .unwrap_or_default();
    let program = Path::new(program);
    let launcher = if program.is_absolute() {
        Some(program.to_owned())
    } else if program.components().count() == 1 {
        directories
            .iter()
            .map(|directory| directory.join(program))
            .find(|candidate| executable_file(candidate))
    } else {
        None
    };
    let launcher = launcher.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Sandbox launcher is unavailable",
        )
    })?;
    Ok(launcher)
}

// A launcher lookup's criterion: a regular file, or a link to one, with any execute bit set.
pub(crate) fn executable_file(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & ANY_EXECUTE_BIT != 0)
}

// Kills bwrap and the sandbox init, reaps bwrap within a bound, and leaves the Jailed finished.
pub fn kill_tree(jailed: &mut Jailed) {
    let bwrap = jailed.child.id() as i32;
    // Ownership is proven before any kill: after the reap the kernel reparents the init, so a later check refuses every time.
    let killed = kill_owned(wait_for_pid(&jailed.sandbox_pid), bwrap);
    let pid = jailed.child.id() as i32;
    let _ = crate::procsignal::signal_group(pid, SIGKILL);
    let _ = jailed.child.kill();
    // A held reap may finish on another thread, so no caller waits on or signals this child again.
    crate::backend::jailreap::reap_or_hand_off(&mut jailed.child);
    wait_gone(killed);
}

fn wait_for_pid(out: &AtomicSandboxPid) -> SandboxPid {
    for _ in 0..STATUS_WAIT_MS / STATUS_STEP_MS {
        let pid = out.load(Ordering::SeqCst);
        if pid != SandboxPid::Pending {
            return pid;
        }
        std::thread::sleep(Duration::from_millis(STATUS_STEP_MS));
    }
    out.load(Ordering::SeqCst)
}

fn wait_gone(pid: Option<NonZeroI32>) {
    let Some(pid) = pid else { return };
    for _ in 0..WAIT_GONE_SECS * 1000 / WAIT_GONE_STEP_MS {
        if crate::procsignal::signal_process(pid.get(), 0).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(WAIT_GONE_STEP_MS));
    }
}

#[cfg(test)]
#[path = "jail_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "jail_path_tests.rs"]
mod path_tests;
