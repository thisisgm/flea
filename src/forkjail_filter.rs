// The seccomp filter every job child installs last: no metadata writes, no new processes, no foreign calling convention.
use std::os::raw::{c_int, c_ulong};

unsafe extern "C" {
    fn prctl(option: c_int, ...) -> c_int;
}

// prctl(2) PR_SET_SECCOMP with a classic BPF filter, which the no_new_privs lock_down sets first allows.
const PR_SET_SECCOMP: c_int = 22;
const SECCOMP_MODE_FILTER: u64 = 2;
// seccomp_data holds the call number at byte 0 and the audit arch at byte 4 on every architecture.
pub const SECCOMP_DATA_NR: u32 = 0;
pub const SECCOMP_DATA_ARCH: u32 = 4;
// The low word of seccomp_data.args[0], where clone(2) keeps its flags on little-endian x86_64 and aarch64.
pub const SECCOMP_DATA_ARG0_LOW: u32 = 16;
// The only calling convention a job may use, from linux/audit.h; a compat 32-bit call carries another arch and is killed.
#[cfg(target_arch = "x86_64")]
pub const AUDIT_ARCH_NATIVE: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
pub const AUDIT_ARCH_NATIVE: u32 = 0xc000_00b7;
// A new architecture adds its own arch and call numbers from its asm/unistd_64.h rather than inheriting x86_64's.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("the worker's call filter needs this architecture's audit arch and call numbers");
// An x32 call carries the x86_64 arch and this bit in its number, so it is refused rather than read past the list; aarch64 numbers no call this high.
pub const X32_SYSCALL_BIT: u32 = 0x4000_0000;
// BPF opcodes: load a word of seccomp_data, jump on equal or greater-or-equal against a constant, return a constant.
pub const BPF_LD_W_ABS: u16 = 0x20;
pub const BPF_JEQ_K: u16 = 0x15;
pub const BPF_JGE_K: u16 = 0x35;
pub const BPF_JSET_K: u16 = 0x45;
pub const BPF_RET_K: u16 = 0x06;
pub const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
pub const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
pub const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
pub const EPERM: u32 = 1;
pub const ENOSYS: u32 = 38;
// Landlock leaves a file's mode, owner, times, xattrs and ioctl flags to its owner, which --ro-bind refused with EROFS; numbers from each arch's asm/unistd_64.h, io_uring for its xattr ops.
#[cfg(target_arch = "x86_64")]
pub const METADATA_WRITES: &[(&str, u32)] = &[
    ("ioctl", 16),
    ("chmod", 90),
    ("fchmod", 91),
    ("chown", 92),
    ("fchown", 93),
    ("lchown", 94),
    ("utime", 132),
    ("setxattr", 188),
    ("lsetxattr", 189),
    ("fsetxattr", 190),
    ("removexattr", 197),
    ("lremovexattr", 198),
    ("fremovexattr", 199),
    ("utimes", 235),
    ("fchownat", 260),
    ("futimesat", 261),
    ("fchmodat", 268),
    ("utimensat", 280),
    ("io_uring_setup", 425),
    ("fchmodat2", 452),
    ("setxattrat", 463),
    ("removexattrat", 466),
    ("file_setattr", 469),
];
// aarch64 has only the *at forms of chmod, chown and utime, so its list is shorter and names no call it lacks.
#[cfg(target_arch = "aarch64")]
pub const METADATA_WRITES: &[(&str, u32)] = &[
    ("setxattr", 5),
    ("lsetxattr", 6),
    ("fsetxattr", 7),
    ("removexattr", 14),
    ("lremovexattr", 15),
    ("fremovexattr", 16),
    ("ioctl", 29),
    ("fchmod", 52),
    ("fchmodat", 53),
    ("fchownat", 54),
    ("fchown", 55),
    ("utimensat", 88),
    ("io_uring_setup", 425),
    ("fchmodat2", 452),
    ("setxattrat", 463),
    ("removexattrat", 466),
    ("file_setattr", 469),
];
// A process a job starts would outlive the SIGKILL finish() sends, which the exec path's own bwrap init never allowed.
#[cfg(target_arch = "x86_64")]
pub const NEW_PROCESSES: &[(&str, u32)] = &[("fork", 57), ("vfork", 58)];
// aarch64 has no fork or vfork call; its processes start only through clone, which the thread check below gates.
#[cfg(target_arch = "aarch64")]
pub const NEW_PROCESSES: &[(&str, u32)] = &[];
// clone(2) is allowed only for a thread, which dies with the job; clone3 answers ENOSYS because its flags sit behind a pointer, and glibc falls back to clone.
#[cfg(target_arch = "x86_64")]
pub const SYS_CLONE: u32 = 56;
#[cfg(target_arch = "aarch64")]
pub const SYS_CLONE: u32 = 220;
pub const SYS_CLONE3: u32 = 435;
pub const CLONE_THREAD: u32 = 0x0001_0000;

// struct sock_filter and struct sock_fprog from linux/filter.h.
#[repr(C)]
pub struct SockFilter {
    pub code: u16,
    pub jt: u8,
    pub jf: u8,
    pub k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

/// A foreign arch is killed, an x32 call, a listed call or a clone that is not a thread answers EPERM, clone3 answers ENOSYS, and every other call runs.
pub fn call_filter() -> Option<Vec<SockFilter>> {
    let refused: Vec<u32> = METADATA_WRITES
        .iter()
        .chain(NEW_PROCESSES)
        .map(|(_, number)| *number)
        .collect();
    let x32_check = 4;
    let first_listed = x32_check + 1;
    let clone3_check = first_listed + refused.len();
    let clone_check = clone3_check + 1;
    let thread_check = clone_check + 2;
    let allow = thread_check + 1;
    let refuse = allow + 1;
    let no_such_call = refuse + 1;
    // A BPF jump counts the instructions it skips after the one that jumps.
    let skip = |from: usize, to: usize| u8::try_from(to - from - 1).ok();
    let op = |code, jt, jf, k| SockFilter { code, jt, jf, k };
    let mut program = vec![
        op(BPF_LD_W_ABS, 0, 0, SECCOMP_DATA_ARCH),
        op(BPF_JEQ_K, 1, 0, AUDIT_ARCH_NATIVE),
        op(BPF_RET_K, 0, 0, SECCOMP_RET_KILL_PROCESS),
        op(BPF_LD_W_ABS, 0, 0, SECCOMP_DATA_NR),
        op(BPF_JGE_K, skip(x32_check, refuse)?, 0, X32_SYSCALL_BIT),
    ];
    for (i, number) in refused.iter().enumerate() {
        program.push(op(BPF_JEQ_K, skip(first_listed + i, refuse)?, 0, *number));
    }
    program.push(op(
        BPF_JEQ_K,
        skip(clone3_check, no_such_call)?,
        0,
        SYS_CLONE3,
    ));
    program.push(op(BPF_JEQ_K, 0, skip(clone_check, allow)?, SYS_CLONE));
    program.push(op(BPF_LD_W_ABS, 0, 0, SECCOMP_DATA_ARG0_LOW));
    program.push(op(
        BPF_JSET_K,
        skip(thread_check, allow)?,
        skip(thread_check, refuse)?,
        CLONE_THREAD,
    ));
    program.push(op(BPF_RET_K, 0, 0, SECCOMP_RET_ALLOW));
    program.push(op(BPF_RET_K, 0, 0, SECCOMP_RET_ERRNO | EPERM));
    program.push(op(BPF_RET_K, 0, 0, SECCOMP_RET_ERRNO | ENOSYS));
    (program.len() == no_such_call + 1).then_some(program)
}

pub(super) fn install_call_filter() -> Option<()> {
    let program = call_filter()?;
    let filter = SockFprog {
        len: u16::try_from(program.len()).ok()?,
        filter: program.as_ptr(),
    };
    let installed = unsafe {
        prctl(
            PR_SET_SECCOMP,
            SECCOMP_MODE_FILTER as c_ulong,
            &filter as *const SockFprog as c_ulong,
            0 as c_ulong,
            0 as c_ulong,
        )
    };
    (installed == 0).then_some(())
}
