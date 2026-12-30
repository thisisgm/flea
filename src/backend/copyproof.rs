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

const CHUNK: usize = 64 * 1024;
const STALLED: Duration = Duration::from_secs(2);

pub(super) fn hasher() -> Context {
    Context::new(&SHA512_256)
}

pub(super) struct Proof {
    len: u64,
    digest: Digest,
}

impl Proof {
    pub(super) fn new(len: u64, digest: Context) -> Self {
        Self { len, digest: digest.finish() }
    }

    pub(super) fn verify(
        &self,
        file: Option<&File>,
        at: &Path,
        cancel: &AtomicBool,
    ) -> io::Result<Metadata> {
        self.verify_with(file, at, cancel, false, Ok)
    }

    pub(super) fn verify_stream(
        &self, writer: &File, at: &Path, cancel: &AtomicBool, discarding_cancelled_copy: bool,
    ) -> io::Result<Metadata> {
        let writer = writer.try_clone()?;
        self.verify_with(None, at, cancel, discarding_cancelled_copy, move |meta| {
            if !ItemIdentity::record(&meta).unchanged_for_move(&ItemIdentity::record(&writer.metadata()?)) {
                return Err(changed());
            }
            Ok(meta)
        })
    }

    fn verify_with(
        &self, file: Option<&File>, at: &Path, cancel: &AtomicBool,
        discarding_cancelled_copy: bool,
        checked: impl FnOnce(Metadata) -> io::Result<Metadata> + Send + 'static,
    ) -> io::Result<Metadata> {
        let file = file.map(File::try_clone).transpose()?;
        let (at, len, expected) = (at.to_path_buf(), self.len, self.digest);
        bounded(cancel, discarding_cancelled_copy, move |check| {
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
            let digest = digest_file(&file, len, check)?.finish();
            if digest.as_ref() != expected.as_ref() {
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
        bounded(cancel, false, move |check| {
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
    io::Error::other(super::landed::FILE_UNCONFIRMED)
}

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
    cancel: &AtomicBool,
    discarding_cancelled_copy: bool,
    verify: impl FnOnce(&Check) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    // Cleanup of a cancelled Copy may prove its prefix within one fixed deadline.
    let stopped = || !discarding_cancelled_copy && cancel.load(Relaxed);
    if stopped() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let slot = copyread::WorkerSlot::claim().ok_or(io::ErrorKind::WouldBlock)?;
    let check = Arc::new(Check::default());
    let worker = Arc::clone(&check);
    let (send, recv) = mpsc::channel();
    copyread::spawn_reader(move || {
        let _slot = slot;
        let result = worker.running().and_then(|()| verify(&worker));
        let _ = send.send(result);
    })?;
    let mut last = 0;
    let mut deadline = Instant::now() + STALLED;
    let result = loop {
        if stopped() {
            break Err(io::ErrorKind::Interrupted.into());
        }
        match recv.recv_timeout(copyread::CANCEL_POLL) {
            Ok(result) if !stopped() => break result,
            Ok(_) => break Err(io::ErrorKind::Interrupted.into()),
            Err(RecvTimeoutError::Disconnected) => break Err(io::ErrorKind::BrokenPipe.into()),
            Err(RecvTimeoutError::Timeout) => {
                let chunks = check.chunks.load(Relaxed);
                if !discarding_cancelled_copy && chunks != last {
                    last = chunks;
                    deadline = Instant::now() + STALLED;
                } else if Instant::now() >= deadline {
                    break Err(io::ErrorKind::TimedOut.into());
                }
            }
        }
    };
    check.stopped.store(true, Relaxed);
    result
}
