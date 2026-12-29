// A warm worker that forks one confined child per job: the thumbnail worker (`flea --thumb-worker`) and the preview worker (`flea-gui --preview-worker`) share it; see AGENTS.md "Thumbnail worker".
use crate::fdpass;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::raw::{c_int, c_long, c_ulong};
use std::os::unix::process::ExitStatusExt;
use std::time::{Duration, Instant};

// The worker's first byte: it can serve, or the kernel's Landlock cannot hold a job.
pub const READY: u8 = b'R';
pub const NO_LANDLOCK: u8 = b'K';
// Each job's one verdict: success, file refusal, machine failure, or output space exhaustion.
pub const SUCCEEDED: u8 = b'S';
pub const FAILED: u8 = b'F';
pub const NOT_STARTED: u8 = b'N';
pub const JOB_MACHINE: u8 = b'M';
// A decoder explicitly rejected an image, distinct from a killed or crashed child.
pub const BAD_IMAGE: u8 = b'B';
pub const NO_CODEC: u8 = b'L';
pub const NO_SPACE: u8 = b'E';
// A caller may end its own job: this one byte with no descriptor on its reply socket, answered by CANCELLED once the child is reaped.
pub const CANCEL: u8 = b'C';
pub const CANCELLED: u8 = b'X';
// The child keeps the two job files here, so the path a decoder is handed is a constant.
pub const INPUT_FD: RawFd = 3;
pub const OUTPUT_FD: RawFd = 4;
const FIRST_UNUSED_FD: u32 = 5;
// Descriptors are parked above this while the low numbers are rearranged, so no dup2 lands on one still needed.
pub const PARK_FD: c_int = 100;
// The child's exit codes: a verdict on the file, or a failure of this machine that judges nothing.
pub const CHILD_OK: i32 = 0;
pub const CHILD_REFUSED: i32 = 1;
pub const CHILD_MACHINE: i32 = 2;
pub const CHILD_NO_SPACE: i32 = 3;
pub const CHILD_BAD_IMAGE: i32 = 4;
pub const CHILD_NO_CODEC: i32 = 5;
pub const CHILD_JOB_MACHINE: i32 = 6;

// prctl(2): not dumpable, so no process of this user can ptrace the worker or read its descriptors; no new privileges, which Landlock requires.
const PR_SET_DUMPABLE: c_int = 4;
const PR_SET_NO_NEW_PRIVS: c_int = 38;
// setrlimit(2) resources, and the two values prlimit applies on the exec path.
pub const RLIMIT_CPU: c_int = 0;
pub const RLIMIT_AS: c_int = 9;
pub const RLIMIT_FSIZE: c_int = 1;
// Landlock's two syscalls, numbered alike on x86_64 and aarch64, and the flag that asks create_ruleset for the ABI version.
const SYS_LANDLOCK_CREATE_RULESET: c_long = 444;
const SYS_LANDLOCK_RESTRICT_SELF: c_long = 446;
const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
// Every filesystem right that writes, creates, removes, renames or truncates; reads are not handled, so libraries and the input still open.
const LANDLOCK_WRITE_V1: u64 = (1 << 1) | (0x1ff << 4);
const LANDLOCK_REFER_V2: u64 = 1 << 13;
pub const LANDLOCK_TRUNCATE_V3: u64 = 1 << 14;
pub const LANDLOCK_WRITE_RIGHTS: u64 = LANDLOCK_WRITE_V1 | LANDLOCK_REFER_V2 | LANDLOCK_TRUNCATE_V3;
// Truncation is a right only from ABI 3, and a job that could truncate its input would be weaker than the exec path's --ro-bind.
const LANDLOCK_TRUNCATE_ABI: i64 = 3;
// From ABI 6 a scoped child can signal nothing outside its own domain, so not a sibling and not the worker.
const LANDLOCK_SCOPE_SIGNAL: u64 = 1 << 1;
pub const LANDLOCK_SCOPE_SIGNAL_ABI: i64 = 6;
// poll(2) POLLIN, and EINTR, which is a retry.
pub const POLLIN: i16 = 1;
const EINTR: i32 = 4;
pub const SIGKILL: c_int = 9;
// fcntl(2) F_DUPFD_CLOEXEC.
pub const F_DUPFD_CLOEXEC: c_int = 1030;
#[path = "forkjail_filter.rs"]
mod filter;
use filter::install_call_filter;
pub use filter::*;
#[path = "forkjail_jobs.rs"]
mod jobs;
pub use jobs::*;
#[cfg(test)]
#[path = "forkjail_tests.rs"]
mod tests;

#[repr(C)]
pub struct PollFd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

#[repr(C)]
pub struct RLimit {
    pub current: u64,
    pub maximum: u64,
}

// struct landlock_ruleset_attr; a kernel older than a field accepts it while that field is zero.
#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

// std already links the system libc, so every symbol is declared here rather than taking a crate.
unsafe extern "C" {
    fn prctl(option: c_int, ...) -> c_int;
    fn setrlimit(resource: c_int, limit: *const RLimit) -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
    fn fork() -> c_int;
    fn _exit(code: c_int) -> !;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn pidfd_open(pid: c_int, flags: u32) -> c_int;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn dup2(old: c_int, new: c_int) -> c_int;
    fn close_range(first: u32, last: u32, flags: c_int) -> c_int;
}

/// The resource limits a job child runs under.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub cpu_seconds: u32,
    pub address_space: u64,
    // The largest file the child may write; a memfd counts as one.
    pub file_size: u64,
}

/// One job the worker agreed to start: its limits, its wall clock, and what its confined child does.
pub struct Plan<'a> {
    pub limits: Limits,
    pub deadline: Duration,
    // Runs in the confined child with the input on INPUT_FD and the output on OUTPUT_FD; the return is the exit code.
    pub work: Box<dyn FnOnce() -> i32 + 'a>,
}

/// Makes the worker undumpable, so no process of this user can ptrace it or read its descriptors.
pub fn forbid_dumping() {
    // SAFETY: PR_SET_DUMPABLE takes an integer flag and no pointers.
    unsafe {
        prctl(
            PR_SET_DUMPABLE,
            0 as c_ulong,
            0 as c_ulong,
            0 as c_ulong,
            0 as c_ulong,
        )
    };
}

/// The Landlock ABI version, or None on a kernel whose Landlock cannot deny a truncation, which gets no worker.
pub fn landlock_abi() -> Option<i64> {
    // SAFETY: The Landlock version query requires a null attribute pointer and size zero.
    let abi = unsafe {
        syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<RulesetAttr>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    (abi >= LANDLOCK_TRUNCATE_ABI).then_some(abi)
}

// After this the child can open nothing for writing, truncate, create or remove nothing, and signal nothing outside itself.
fn lock_down(abi: i64) -> Option<()> {
    // corner: before ABI 6 there is no signal scope, so a child there could still signal its siblings.
    let scoped = if abi >= LANDLOCK_SCOPE_SIGNAL_ABI {
        LANDLOCK_SCOPE_SIGNAL
    } else {
        0
    };
    let attr = RulesetAttr {
        handled_access_fs: LANDLOCK_WRITE_RIGHTS,
        handled_access_net: 0,
        scoped,
    };
    // SAFETY: attr matches the supplied size, and a successful syscall returns an owned ruleset fd.
    unsafe {
        let ruleset = syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            &attr as *const RulesetAttr,
            std::mem::size_of::<RulesetAttr>(),
            0u32,
        );
        if ruleset < 0 {
            return None;
        }
        let ruleset = OwnedFd::from_raw_fd(ruleset as RawFd);
        (syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) == 0).then_some(())
    }
}

fn no_new_privileges() -> Option<()> {
    // SAFETY: PR_SET_NO_NEW_PRIVS takes integer flags and no pointers.
    (unsafe {
        prctl(
            PR_SET_NO_NEW_PRIVS,
            1 as c_ulong,
            0 as c_ulong,
            0 as c_ulong,
            0 as c_ulong,
        )
    } == 0)
        .then_some(())
}

/// Seal a one-shot namespace worker that already holds its bounded input and output files.
pub fn confine_preopened() -> Option<()> {
    forbid_dumping();
    no_new_privileges()?;
    // The read-only namespace and fixed output bind mounts also cover kernels without Landlock.
    if let Some(abi) = landlock_abi() {
        lock_down(abi)?;
    }
    install_call_filter()
}

// The child's whole descriptor table becomes /dev/null on 0 to 2, the input on 3 and the output on 4.
fn keep_only_the_job(input: RawFd, output: RawFd) -> Option<()> {
    let null = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")
        .ok()?
        .into_raw_fd();
    // SAFETY: This runs in the job child and only rearranges its own descriptors.
    unsafe {
        let parked = [
            fcntl(null, F_DUPFD_CLOEXEC, PARK_FD),
            fcntl(input, F_DUPFD_CLOEXEC, PARK_FD),
            fcntl(output, F_DUPFD_CLOEXEC, PARK_FD),
        ];
        if parked.iter().any(|fd| *fd < 0) {
            return None;
        }
        let [null, input, output] = parked;
        for (from, to) in [
            (null, 0),
            (null, 1),
            (null, 2),
            (input, INPUT_FD),
            (output, OUTPUT_FD),
        ] {
            if dup2(from, to) != to {
                return None;
            }
        }
        (close_range(FIRST_UNUSED_FD, u32::MAX, 0) == 0).then_some(())
    }
}

fn set_limit(resource: c_int, value: u64) -> Option<()> {
    let limit = RLimit {
        current: value,
        maximum: value,
    };
    // SAFETY: limit is initialized and lives through the setrlimit call.
    (unsafe { setrlimit(resource, &limit) } == 0).then_some(())
}

/// Everything that has to hold before a byte of the file is decoded; any failure judges no file.
pub fn confine(input: RawFd, output: RawFd, abi: i64, limits: Limits) -> Option<()> {
    keep_only_the_job(input, output)?;
    set_limit(RLIMIT_CPU, u64::from(limits.cpu_seconds))?;
    set_limit(RLIMIT_AS, limits.address_space)?;
    set_limit(RLIMIT_FSIZE, limits.file_size)?;
    no_new_privileges()?;
    lock_down(abi)?;
    install_call_filter()
}

// Runs in the forked child and never returns: the exit code is the verdict, and a panic is caught so it never unwinds into the worker's loop.
fn child(
    input: RawFd,
    output: RawFd,
    abi: i64,
    limits: Limits,
    work: Box<dyn FnOnce() -> i32 + '_>,
) -> ! {
    let verdict = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        match confine(input, output, abi, limits) {
            None => CHILD_MACHINE,
            Some(()) => work(),
        }
    }));
    // SAFETY: Only the forked job calls child, and _exit skips inherited cleanup.
    unsafe { _exit(verdict.unwrap_or(CHILD_MACHINE)) }
}
