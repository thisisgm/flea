// The launch's readahead in a process of its own: exec ends every thread of the launcher, and a forked child outlives it.
use std::fs::File;
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::path::{Path, PathBuf};

// A folder on a share that stopped answering would hold the child for as long as the share does, so the kernel ends it.
const LIFE_SECONDS: u32 = 10;
const NAME: &std::ffi::CStr = c"flea-readahead";
// Ahead of the filter, so an empty filter differs from a launcher that ended without one.
const TOLD: u8 = b'=';
const MAX_FILTER_BYTES: u64 = 16 * 1024;

/// The running child. The window reaps it after exec, which keeps the launcher's process and its children.
pub struct Helper {
    pid: i32,
    filter: Option<PipeWriter>,
}

impl Helper {
    /// Forks while the launcher still has one thread; None leaves the readahead to the caller.
    pub fn start(list: Option<PathBuf>, binary: &Path) -> Option<Self> {
        // A fork copies only the calling thread, and a lock another one held would stay held in the child.
        if std::fs::read_dir("/proc/self/task").ok()?.count() != 1 {
            return None;
        }
        let (told, filter) = std::io::pipe().ok()?;
        // SAFETY: this process has one thread, checked above, so the child may use the allocator, files and threads.
        match unsafe { libc::fork() } {
            0 => {
                drop(filter);
                serve(list, binary, told)
            }
            pid if pid > 0 => Some(Self {
                pid,
                filter: Some(filter),
            }),
            _ => None,
        }
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }

    /// Names the drivers the loader will skip, comma-separated, once the launcher knows them.
    pub fn tell_filter(&mut self, disabled: &str) {
        if let Some(mut pipe) = self.filter.take() {
            // A child that needs no driver has closed its end, and the launch goes on either way.
            let _ = pipe.write_all(&[&[TOLD], disabled.as_bytes()].concat());
        }
    }
}

fn serve(list: Option<PathBuf>, binary: &Path, told: PipeReader) -> ! {
    // SAFETY: each call takes plain integers or a static string and changes only this child.
    unsafe {
        libc::alarm(LIFE_SECONDS);
        libc::setpgid(0, 0);
        libc::prctl(libc::PR_SET_NAME, NAME.as_ptr());
    }
    if let Some(told) = release_descriptors(told) {
        super::cold::warm(list.as_deref(), binary, move || heard(told));
    }
    // SAFETY: _exit skips the launcher's exit handlers, which are the parent's to run.
    unsafe { libc::_exit(0) }
}

// Moves a kept reader above 0..=2 so redirecting standard descriptors to /dev/null never overwrites it.
fn relocate_above_stdio(told: PipeReader) -> Option<PipeReader> {
    relocate_to_at_least(told, 3)
}

fn relocate_to_at_least(told: PipeReader, min_fd: i32) -> Option<PipeReader> {
    if told.as_raw_fd() >= min_fd {
        return Some(told);
    }
    // SAFETY: told is an open descriptor owned by this process; F_DUPFD_CLOEXEC returns a new descriptor >= min_fd.
    let moved = unsafe { libc::fcntl(told.as_raw_fd(), libc::F_DUPFD_CLOEXEC, min_fd) };
    if moved < 0 {
        return None;
    }
    drop(told);
    // SAFETY: `moved` is a fresh owned pipe descriptor returned by fcntl above.
    Some(unsafe { PipeReader::from_raw_fd(moved) })
}

// Whoever reads the launcher's output waits for every copy of the pipe to close, so the child holds none of them.
fn release_descriptors(told: PipeReader) -> Option<PipeReader> {
    let told = relocate_above_stdio(told)?;
    let kept = told.as_raw_fd();
    let null = File::options().read(true).write(true).open("/dev/null").ok()?;
    // The range below closes it, and a File that finds its descriptor already closed aborts the process.
    let null = null.into_raw_fd();
    // SAFETY: `kept` is > 2 and nothing else in this child uses any other descriptor after this.
    let redirected = unsafe { (0..=2).all(|standard| libc::dup2(null, standard) == standard) };
    if !redirected {
        return None;
    }
    let closed = unsafe { close_between(3, kept - 1) && close_between(kept + 1, i32::MAX) }
        || close_others_from_proc(kept);
    closed.then_some(told)
}

unsafe fn close_between(first: i32, last: i32) -> bool {
    // SAFETY: the caller owns every descriptor in the range.
    first > last || unsafe { libc::close_range(first as u32, last as u32, 0) } == 0
}

// Fallback when close_range is absent (pre-5.9 kernels) or denied by seccomp.
fn close_others_from_proc(kept: i32) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return false;
    };
    let mut to_close = Vec::new();
    for entry in entries.flatten() {
        if let Some(fd) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            && fd > 2
            && fd != kept
        {
            to_close.push(fd);
        }
    }
    for fd in to_close {
        // SAFETY: only closing descriptors > 2 other than `kept` in the single-threaded helper child.
        unsafe { libc::close(fd) };
    }
    true
}

fn heard(pipe: impl Read) -> Option<String> {
    let mut text = Vec::new();
    pipe.take(MAX_FILTER_BYTES).read_to_end(&mut text).ok()?;
    let (told, filter) = text.split_first()?;
    (*told == TOLD)
        .then(|| String::from_utf8(filter.to_vec()).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_filter_differs_from_a_launcher_that_said_nothing() {
        assert_eq!(heard(&b""[..]), None);
        assert_eq!(heard(&b"="[..]).as_deref(), Some(""));
        assert_eq!(
            heard(&b"=a.json,b.json"[..]).as_deref(),
            Some("a.json,b.json")
        );
        assert_eq!(heard(&b"a.json"[..]), None);
    }

    #[test]
    fn a_process_with_threads_never_forks() {
        // The test harness runs this on a thread beside its own.
        assert!(Helper::start(None, Path::new("/nonexistent")).is_none());
    }

    #[test]
    fn relocate_above_stdio_preserves_filter_payload() {
        let (told, mut writer) = std::io::pipe().unwrap();
        writer.write_all(b"=nvidia_icd.json").unwrap();
        drop(writer);
        let original = told.as_raw_fd();
        let moved = relocate_to_at_least(told, original + 1).unwrap();
        assert!(moved.as_raw_fd() > original);
        let moved = relocate_above_stdio(moved).unwrap();
        assert!(moved.as_raw_fd() > 2);
        assert_eq!(heard(moved).as_deref(), Some("nvidia_icd.json"));
    }
}
