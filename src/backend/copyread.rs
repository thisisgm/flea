// The source and its existing chunk buffer, kept apart from the destination writer.
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// Linux FUSE_SUPER_MAGIC includes GVFS and MTP mounts, even when reached through a symlinked parent.
pub(crate) const FUSE_MAGIC: i64 = 0x65735546;
pub(crate) const NFS_MAGIC: i64 = 0x6969;
// Worker reads poll Cancel every 25 ms; synchronous cleanup still waits for an unresponsive destination device.
pub(super) const CANCEL_POLL: Duration = Duration::from_millis(25);
// Four workers bound the threads, source descriptors and chunk buffers retained by cancelled FUSE reads.
const MAX_READ_WORKERS: usize = 4;
static LIVE_READ_WORKERS: AtomicUsize = AtomicUsize::new(0);
// Local sources keep the original chunk sizes and direct read, with no channel or extra data copy.
pub(super) const CHUNK: usize = 256 * 1024;
// Non-local sources scale up to st_blksize within this cap to bound memory and cancel latency.
const MAX_REMOTE_CHUNK: usize = 4 * 1024 * 1024;
const SMALL_CHUNK: usize = 8 * 1024;
// lseek(2) whence values and the errors a hole search answers, the same on x86_64 and aarch64.
const SEEK_SET: i32 = 0;
const SEEK_DATA: i32 = 3;
const SEEK_HOLE: i32 = 4;
const ENXIO: i32 = 6;
const EINVAL: i32 = 22;
const EOPNOTSUPP: i32 = 95;

unsafe extern "C" {
    fn lseek(fd: i32, offset: i64, whence: i32) -> i64;
}

pub(super) struct WorkerSlot;

impl WorkerSlot {
    pub(super) fn claim() -> Option<WorkerSlot> {
        LIVE_READ_WORKERS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |live| {
                if live < MAX_READ_WORKERS {
                    Some(live + 1)
                } else {
                    None
                }
            })
            .ok()
            .map(|_| WorkerSlot)
    }
}

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        LIVE_READ_WORKERS.fetch_sub(1, Ordering::Relaxed);
    }
}

struct PendingRead {
    request: Sender<Vec<u8>>,
    result: Receiver<(Vec<u8>, io::Result<usize>)>,
}

impl PendingRead {
    fn start(file: File) -> Result<PendingRead, File> {
        #[cfg(test)]
        let stand_in = TEST_READER.with(|slot| slot.borrow_mut().take());
        let Some(slot) = WorkerSlot::claim() else {
            return Err(file);
        };
        // The handoff keeps the original descriptor available if spawning fails, without a duplicate descriptor.
        let held = Arc::new(Mutex::new(Some(file)));
        let worker = Arc::clone(&held);
        let (request, buffers) = mpsc::channel::<Vec<u8>>();
        let (answers, result) = mpsc::channel();
        // The worker owns only the source and one moved buffer, never a destination descriptor or path.
        let spawned = spawn_reader(move || {
            // Declared first so the slot outlives source close and every chunk buffer, including on unwind.
            let _slot = slot;
            let reader = worker.lock().unwrap().take().unwrap();
            #[cfg(test)]
            let reader: Box<dyn Read + Send> = stand_in.unwrap_or_else(|| Box::new(reader));
            let mut reader = reader;
            while let Ok(mut buffer) = buffers.recv() {
                let answer = reader.read(&mut buffer);
                if answers.send((buffer, answer)).is_err() {
                    break;
                }
            }
        });
        match spawned {
            Ok(_) => Ok(PendingRead { request, result }),
            Err(_) => {
                let file = held.lock().unwrap().take().unwrap();
                Err(file)
            }
        }
    }
}

pub(super) fn spawn_reader(work: impl FnOnce() + Send + 'static) -> io::Result<std::thread::JoinHandle<()>> {
    #[cfg(test)]
    if TEST_SPAWN_FAILURE.with(|slot| slot.replace(false)) {
        return Err(io::ErrorKind::Other.into());
    }
    std::thread::Builder::new()
        .name("flea-copy-read".into())
        .spawn(work)
}

enum Source {
    File(File),
    Pending(PendingRead),
}

pub(super) struct Reader {
    source: Source,
    chunk: usize,
}

impl Reader {
    pub(super) fn new(file: super::regfile::RegularFile, size: u64, blksize: u64, magic: Option<i64>) -> Reader {
        let file = file.into_inner();
        let isolated = magic == Some(FUSE_MAGIC);
        #[cfg(test)]
        let isolated = isolated || TEST_READER.with(|slot| slot.borrow().is_some());
        let source = if isolated {
            match PendingRead::start(file) {
                Ok(pending) => Source::Pending(pending),
                Err(file) => Source::File(file),
            }
        } else {
            Source::File(file)
        };
        let remote = magic.is_some_and(|m| m == FUSE_MAGIC || super::extclass::magic_is_network(m));
        let cap = if remote {
            usize::try_from(blksize).unwrap_or(CHUNK).clamp(CHUNK, MAX_REMOTE_CHUNK)
        } else {
            CHUNK
        };
        let chunk = usize::try_from(size).map_or(cap, |len| len.clamp(SMALL_CHUNK, cap));
        Reader { source, chunk }
    }

    pub(super) fn file(&self) -> Option<&File> {
        match &self.source {
            Source::File(file) => Some(file),
            Source::Pending(_) => None,
        }
    }

    #[cfg(test)]
    fn read(&mut self, buffer: &mut Vec<u8>, cancel: &AtomicBool) -> io::Result<usize> {
        self.read_upto(buffer, cancel, u64::MAX)
    }

    // A local read stops at `most` bytes, the end of the data extent a sparse copy is in.
    pub(super) fn read_upto(
        &mut self,
        buffer: &mut Vec<u8>,
        cancel: &AtomicBool,
        most: u64,
    ) -> io::Result<usize> {
        if buffer.len() < self.chunk {
            #[cfg(test)]
            if buffer.capacity() < self.chunk {
                BUFFERS.with(|v| v.borrow_mut().push(self.chunk));
            }
            buffer.resize(self.chunk, 0);
        }
        match &mut self.source {
            Source::File(file) => {
                let len = usize::try_from(most).map_or(self.chunk, |most| most.min(self.chunk));
                file.read(&mut buffer[..len])
            }
            Source::Pending(pending) => {
                buffer.truncate(self.chunk);
                pending
                    .request
                    .send(std::mem::take(buffer))
                    .map_err(|_| io::ErrorKind::BrokenPipe)?;
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                    match pending.result.recv_timeout(CANCEL_POLL) {
                        Ok((returned, answer)) => {
                            *buffer = returned;
                            return answer;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => {
                            return Err(io::ErrorKind::BrokenPipe.into())
                        }
                    }
                }
            }
        }
    }
}

impl Reader {
    // Seek the source to the next data extent. Isolated sources already read sequentially.
    pub(super) fn extent(&mut self, pos: u64, len: u64) -> io::Result<Option<(u64, u64)>> {
        let Source::File(file) = &self.source else { return Ok(Some((pos, len))) };
        let extent = data_extent(file, pos, len)?;
        if let Some((start, _)) = extent {
            seek_at(file, start, SEEK_SET)?;
        }
        Ok(extent)
    }

    // Another inode, length or mtime than when the copy began; the descriptor answers, or the path for an isolated read.
    pub(super) fn changed(&self, before: &std::fs::Metadata, path: &std::path::Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let now = match &self.source {
            Source::File(file) => file.metadata(),
            Source::Pending(_) => path.symlink_metadata(),
        };
        let shape = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
        now.is_ok_and(|now| shape(&now) != shape(before))
    }
}

fn seek_at(file: &File, offset: u64, whence: i32) -> io::Result<u64> {
    let offset = i64::try_from(offset).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: The borrowed file keeps the descriptor live, the offset fits Linux off_t, and callers use SEEK_SET, SEEK_DATA or SEEK_HOLE.
    let found = unsafe { lseek(file.as_raw_fd(), offset, whence) };
    u64::try_from(found).map_err(|_| io::Error::last_os_error())
}

// A filesystem without extent support is one dense extent through EOF. Some drivers
// answer ENXIO when unsupported, so confirm a final hole with SEEK_HOLE.
pub(super) fn data_extent(file: &File, offset: u64, len: u64) -> io::Result<Option<(u64, u64)>> {
    let unsupported = |e: &io::Error| matches!(e.raw_os_error(),
        Some(ENXIO | EINVAL | EOPNOTSUPP | libc::ENOSYS));
    let start = match seek_at(file, offset, SEEK_DATA) {
        Ok(start) => start,
        Err(e) if unsupported(&e) => {
            if e.raw_os_error() == Some(ENXIO) && seek_at(file, offset, SEEK_HOLE).is_ok_and(|hole| hole == offset) {
                return Ok(None);
            }
            return Ok(Some((offset, len)));
        }
        Err(e) => return Err(e),
    };
    match seek_at(file, start, SEEK_HOLE) {
        Ok(end) if offset <= start && start < end && end <= len => Ok(Some((start, end))),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(e) if unsupported(&e) => Ok(Some((offset, len))),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
thread_local! {
    static TEST_READER: std::cell::RefCell<Option<Box<dyn Read + Send>>> = const { std::cell::RefCell::new(None) };
    static BUFFERS: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    static TEST_SPAWN_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
static TEST_WORKERS: Mutex<()> = Mutex::new(());

// A released reader frees its slot within milliseconds; five seconds only absorbs a loaded test host.
#[cfg(test)]
const WORKER_RELEASE_DEADLINE: Duration = Duration::from_secs(5);

#[cfg(test)]
fn wait_for_workers() {
    let started = std::time::Instant::now();
    while LIVE_READ_WORKERS.load(Ordering::Relaxed) != 0 {
        assert!(
            started.elapsed() < WORKER_RELEASE_DEADLINE,
            "released source readers must free their worker slots"
        );
        std::thread::yield_now();
    }
}

// Worker-using tests serialize on the process-wide cap and wait for the previous test's detached cleanup.
#[cfg(test)]
pub(crate) fn test_workers() -> std::sync::MutexGuard<'static, ()> {
    let held = TEST_WORKERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    wait_for_workers();
    held
}

// The next copy on this thread opens and checks its source normally, then reads this deterministic stand-in.
#[cfg(test)]
pub(super) fn test_reader(reader: impl Read + Send + 'static) {
    TEST_READER.with(|slot| *slot.borrow_mut() = Some(Box::new(reader)));
}

// Test seam: the length of every copy buffer this thread allocated since the last read.
#[cfg(test)]
pub(super) fn test_take_buffers() -> Vec<usize> {
    BUFFERS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

#[cfg(test)]
#[path = "copyread_tests.rs"]
mod tests;
