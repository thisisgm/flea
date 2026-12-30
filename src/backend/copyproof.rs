// Compare completed bytes against the transfer, with a shared limit on stalled readers.
use crate::backend::{copyread, regfile, undo::ItemIdentity};
use ring::digest::{Context, Digest, SHA512_256};
use std::fs::{File, Metadata};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

#[path = "copysparse.rs"]
mod sparse;
pub(super) use sparse::Sparse;

const CHUNK: usize = 64 * 1024;
const CANCEL_CUTOFF: Duration = Duration::from_secs(2);
const STALLED: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
pub(crate) enum Readback<'a> {
    Active(&'a AtomicBool),
    Cleanup(Instant),
}

impl Readback<'_> {
    pub(crate) fn cleanup() -> Self {
        Self::Cleanup(Instant::now() + CANCEL_CUTOFF)
    }

    pub(crate) fn running(self) -> io::Result<()> {
        match self {
            Self::Active(cancel) if cancel.load(Relaxed) => Err(io::ErrorKind::Interrupted.into()),
            Self::Cleanup(deadline) if Instant::now() >= deadline => Err(io::ErrorKind::TimedOut.into()),
            _ => Ok(()),
        }
    }

    pub(crate) fn probe<T: Send + 'static>(self, look: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
        bounded(self, |_| Ok(look()))
    }
}

pub(super) fn hasher() -> Context {
    Context::new(&SHA512_256)
}

#[derive(Clone, Copy)]
pub(crate) struct Proof {
    len: u64,
    digest: [u8; 32],
    sparse: bool,
}

impl Proof {
    pub(super) fn new(len: u64, digest: Context) -> Self {
        Self::from_digest(len, digest.finish(), false)
    }

    pub(super) fn sparse(len: u64, sparse: Sparse) -> Self {
        Self::from_digest(len, sparse.finish(len), true)
    }

    fn from_digest(len: u64, digest: Digest, sparse: bool) -> Self {
        let mut bytes = [0; 32];
        bytes.copy_from_slice(digest.as_ref());
        Self { len, digest: bytes, sparse }
    }

    pub(crate) fn recorded(self) -> (bool, [u8; 32]) {
        (self.sparse, self.digest)
    }

    pub(crate) fn from_record(len: u64, sparse: bool, digest: [u8; 32]) -> Self {
        Self { len, sparse, digest }
    }

    pub(crate) fn verify(
        &self,
        file: Option<&File>,
        at: &Path,
        cancel: &AtomicBool,
    ) -> io::Result<Metadata> {
        self.verify_with(file, at, Readback::Active(cancel), Ok)
    }

    pub(crate) fn verify_record(&self, at: &Path, readback: Readback<'_>) -> io::Result<Metadata> {
        self.verify_with(None, at, readback, Ok)
    }

    pub(super) fn verify_stream(
        &self, writer: &File, at: &Path, cancel: &AtomicBool, discarding_cancelled_copy: bool,
    ) -> io::Result<Metadata> {
        let writer = writer.try_clone()?;
        let readback = if discarding_cancelled_copy { Readback::cleanup() } else { Readback::Active(cancel) };
        self.verify_with(None, at, readback, move |meta| {
            if !ItemIdentity::record(&meta).unchanged_for_move(&ItemIdentity::record(&writer.metadata()?)) {
                return Err(changed());
            }
            Ok(meta)
        })
    }

    fn verify_with(
        &self, file: Option<&File>, at: &Path, readback: Readback<'_>,
        checked: impl FnOnce(Metadata) -> io::Result<Metadata> + Send + 'static,
    ) -> io::Result<Metadata> {
        let file = file.map(File::try_clone).transpose()?;
        let at = at.to_path_buf();
        let Self { len, digest: expected, sparse } = *self;
        bounded(readback, move |check| {
            let (file, before) = match file {
                Some(file) => {
                    let before = file.metadata()?;
                    (file, before)
                }
                None => {
                    let (file, before) = regfile::open_if_regular_with_meta(&at, crate::oflags::O_NOFOLLOW)?;
                    (file.into_inner(), before)
                }
            };
            if before.len() != len {
                return Err(changed());
            }
            let digest = if sparse { sparse::read(&file, len, check)? } else { digest_file(&file, len, check)?.finish() };
            if digest.as_ref() != expected {
                return Err(changed());
            }
            checked(verified_meta(&file, &at, before, len)?)
        })
    }

    pub(super) fn compare(
        source: &File,
        at: &Path,
        len: u64,
        cancel: &AtomicBool,
    ) -> io::Result<(Self, Metadata)> {
        let source = source.try_clone()?;
        let at = at.to_path_buf();
        bounded(Readback::Active(cancel), move |check| {
            let (file, before) = regfile::open_if_regular_with_meta(&at, crate::oflags::O_NOFOLLOW)?;
            let mut digest = hasher();
            let (mut from, mut to) = ([0; CHUNK], [0; CHUNK]);
            let mut offset = 0;
            while offset < len {
                let n = (len - offset).min(CHUNK as u64) as usize;
                read_exact_at(&source, &mut from[..n], offset, check)?;
                read_exact_at(file.as_file(), &mut to[..n], offset, check)?;
                if from[..n] != to[..n] {
                    return Err(changed());
                }
                digest.update(&from[..n]);
                offset += n as u64;
            }
            check.running()?;
            Ok((Self::new(len, digest), verified_meta(file.as_file(), &at, before, len)?))
        })
    }
}

fn verified_meta(file: &File, at: &Path, before: Metadata, len: u64) -> io::Result<Metadata> {
    let held = ItemIdentity::record(&before);
    if before.len() != len
        || !held.unchanged_for_move(&ItemIdentity::record(&file.metadata()?))
        || !held.unchanged_for_move(&ItemIdentity::record(&at.symlink_metadata()?))
    {
        return Err(changed());
    }
    Ok(before)
}

fn changed() -> io::Error {
    io::Error::other(Mismatch)
}

pub(crate) fn is_mismatch(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|cause| cause.is::<Mismatch>())
}

#[derive(Debug)]
struct Mismatch;

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(super::landed::FILE_UNCONFIRMED)
    }
}

impl std::error::Error for Mismatch {}

fn digest_file(file: &File, len: u64, check: &Check) -> io::Result<Context> {
    let mut digest = hasher();
    let mut buf = [0; CHUNK];
    let mut offset = 0;
    while offset < len {
        let n = (len - offset).min(CHUNK as u64) as usize;
        read_exact_at(file, &mut buf[..n], offset, check)?;
        digest.update(&buf[..n]);
        offset += n as u64;
    }
    check.running()?;
    Ok(digest)
}

fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64, check: &Check) -> io::Result<()> {
    while !buf.is_empty() {
        check.running()?;
        match file.read_at(buf, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                check.chunks.fetch_add(1, Relaxed);
                offset += n as u64;
                buf = &mut buf[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[derive(Default)]
struct Check {
    stopped: AtomicBool,
    chunks: AtomicU64,
}

impl Check {
    fn running(&self) -> io::Result<()> {
        if self.stopped.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

fn bounded<T: Send + 'static>(
    readback: Readback<'_>,
    verify: impl FnOnce(&Check) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    readback.running()?;
    let slot = copyread::WorkerSlot::claim().ok_or(io::ErrorKind::WouldBlock)?;
    let check = Arc::new(Check::default());
    let worker = Arc::clone(&check);
    let (send, recv) = mpsc::channel();
    let mut deadline = Instant::now() + STALLED;
    copyread::spawn_reader(move || {
        let result = worker.running().and_then(|()| verify(&worker));
        drop(slot);
        let _ = send.send(result);
    })?;
    let mut last = 0;
    let result = loop {
        if let Err(error) = readback.running() {
            break Err(error);
        }
        let wait = match readback {
            Readback::Cleanup(cutoff) => {
                copyread::CANCEL_POLL.min(cutoff.saturating_duration_since(Instant::now()))
            }
            Readback::Active(_) => copyread::CANCEL_POLL,
        };
        match recv.recv_timeout(wait) {
            Ok(result) => break readback.running().and(result),
            Err(RecvTimeoutError::Disconnected) => break Err(io::ErrorKind::BrokenPipe.into()),
            Err(RecvTimeoutError::Timeout) if matches!(readback, Readback::Active(_)) => {
                let chunks = check.chunks.load(Relaxed);
                if chunks != last {
                    last = chunks;
                    deadline = Instant::now() + STALLED;
                } else if Instant::now() >= deadline {
                    break Err(io::ErrorKind::TimedOut.into());
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    check.stopped.store(true, Relaxed);
    result
}
