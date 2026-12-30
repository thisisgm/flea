use super::proof::{hasher, Proof, Sparse};
use super::regular::report_landed;
use super::{cancelled, kernel, At, Progress};
use crate::backend::{copyread::Reader, durable};
use ring::digest::Context;
use std::fs::{File, Metadata};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
#[cfg(test)]
use std::sync::atomic::Ordering;

// 8 MiB is 32 chunks, so one range sync per 32 writes keeps the card live without a syscall per chunk.
pub(crate) const CONFIRM_BYTES: u64 = 8 * 1024 * 1024;
// 1 MiB starts the ramp, so the first confirmed report lands after 1 MiB rather than 16 MiB.
pub(crate) const FIRST_CONFIRM_BYTES: u64 = 1024 * 1024;
// Doubling ramp slices cap at CONFIRM_BYTES, so early progress is quick and steady state matches today.
fn next_slice_len(prev: Option<u64>) -> u64 {
    match prev {
        None => FIRST_CONFIRM_BYTES,
        Some(len) => (len * 2).min(CONFIRM_BYTES),
    }
}

#[cfg(test)]
thread_local! {
    static CANCEL_AFTER_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FORCE_STREAM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) struct StreamOnly(bool);

#[cfg(test)]
impl Drop for StreamOnly {
    fn drop(&mut self) {
        FORCE_STREAM.with(|v| v.set(self.0));
    }
}

#[cfg(test)]
pub(crate) fn test_force_stream() -> StreamOnly {
    StreamOnly(FORCE_STREAM.with(|v| v.replace(true)))
}

// Sample input: test_cancel_after_write(true) raises the copy's own cancel after its first chunk lands; false clears it.
#[cfg(test)]
pub(crate) fn test_cancel_after_write(on: bool) {
    CANCEL_AFTER_WRITE.with(|v| v.set(on));
}

// Production writes every byte; tests can refuse after a partial write without a sick drive.
fn write_chunk(
    file: &mut File, bytes: &[u8], offset: u64, prefix: Option<&mut Prefix>,
) -> io::Result<()> {
    #[cfg(test)]
    if let Some(errno) = TEST_WRITE_FAILURE.with(|v| {
        let mut fault = v.borrow_mut();
        match fault.as_mut() {
            Some((remaining, errno)) if *remaining == 0 => Some(*errno),
            Some((remaining, _)) => {
                *remaining -= 1;
                None
            }
            None => None,
        }
    }) {
        const PARTIAL_DIVISOR: usize = 2;
        write_bytes(file, &bytes[..bytes.len() / PARTIAL_DIVISOR], offset, prefix)?;
        return Err(if errno == 0 {
            std::io::ErrorKind::WriteZero.into()
        } else {
            std::io::Error::from_raw_os_error(errno)
        });
    }
    write_bytes(file, bytes, offset, prefix)
}

fn write_bytes(
    file: &mut File, mut bytes: &[u8], mut offset: u64, prefix: Option<&mut Prefix>,
) -> io::Result<()> {
    let Some(prefix) = prefix else { return file.write_all(bytes) };
    while !bytes.is_empty() {
        match file.write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                prefix.update(offset, &bytes[..n]);
                offset += n as u64;
                bytes = &bytes[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) struct Prefix {
    digest: WrittenBytes,
    len: u64,
}

enum WrittenBytes {
    Dense(Context),
    Sparse(Sparse),
}

impl Prefix {
    pub(super) fn new(sparse: bool) -> Self {
        let digest = if sparse { WrittenBytes::Sparse(Sparse::new()) } else { WrittenBytes::Dense(hasher()) };
        Self { digest, len: 0 }
    }

    fn update(&mut self, offset: u64, bytes: &[u8]) {
        match &mut self.digest {
            WrittenBytes::Dense(digest) => digest.update(bytes),
            WrittenBytes::Sparse(digest) => digest.update(offset, bytes),
        }
        self.len = offset + bytes.len() as u64;
    }

    pub(super) fn finish(self) -> Proof {
        match self.digest {
            WrittenBytes::Dense(digest) => Proof::new(self.len, digest),
            WrittenBytes::Sparse(digest) => Proof::sparse(self.len, digest),
        }
    }
}

pub(super) enum Failure {
    Read(io::Error),
    Write(io::Error),
    Sync(io::Error),
}

#[cfg(test)]
thread_local! {
    static TEST_WRITE_FAILURE: std::cell::RefCell<Option<(usize, i32)>> = const { std::cell::RefCell::new(None) };
}

// Some((1, ENOSPC)) refuses the second write after writing half its bytes; None restores real writes.
#[cfg(test)]
pub(crate) fn test_fail_write(fault: Option<(usize, i32)>) {
    TEST_WRITE_FAILURE.with(|v| *v.borrow_mut() = fault);
}

// st_blocks counts 512-byte units whatever the filesystem block size.
const BLOCK_BYTES: u64 = 512;

pub(super) fn sparse(meta: &Metadata) -> bool {
    meta.blocks().saturating_mul(BLOCK_BYTES) < meta.len()
}

pub(super) struct Transfer<'a> {
    pub dst: At<'a>,
    pub meta: &'a Metadata,
    pub total: u64,
    pub durable: bool,
    pub fast: bool,
    pub holes_kept: bool,
    pub prefix: Option<&'a mut Prefix>,
}

impl Transfer<'_> {
    pub(super) fn run(
        self,
        r: &mut Reader,
        w: &mut File,
        buffer: &mut Vec<u8>,
        p: &mut Progress,
    ) -> Result<(u64, bool), Failure> {
        let Self {
            dst,
            meta: src_meta,
            total,
            durable,
            fast,
            holes_kept,
            mut prefix,
        } = self;
        let mut range = fast
            && !cancelled(p)
            && !r.file().is_some_and(|file| kernel::should_stream_dirty(file, src_meta.len()));
        if let Some(file) = r.file().filter(|_| range && !cancelled(p))
            && kernel::clone(file, w).map_err(Failure::Write)?
        {
            report_bytes(p, src_meta.len(), total);
            return Ok((src_meta.len(), false));
        }
        let mut done: u64 = 0;
        let mut confirmed: u64 = 0;
        // A filesystem without range writeback (some FUSE mounts answer EINVAL) leaves the verdict to the final fsync.
        let mut slicing = durable;
        // Offset of the slice whose writeback started but whose wait is still owed, with its length.
        let mut inflight: Option<(u64, u64)> = None;
        // A file with fewer blocks than its length has holes, which the copy seeks over; a FUSE daemon, or a drive statfs cannot name, may refuse a write past its end, so it takes zeros.
        let sparse = holes_kept && sparse(src_meta);
        // The end of the data extent the copy is in; a dense file is one extent and never asks.
        let mut extent_end = if sparse { 0 } else { u64::MAX };
        loop {
            if cancelled(p) {
                break;
            }
            if done >= extent_end {
                if done >= src_meta.len() {
                    break;
                }
                match r.extent(done, src_meta.len()) {
                    Ok(Some((start, end))) => {
                        if start > done {
                            if let Err(e) = w.seek(SeekFrom::Start(start)) {
                                return Err(Failure::Write(e));
                            }
                            done = start;
                        }
                        extent_end = end;
                    }
                    Ok(None) => break,
                    Err(e) => return Err(Failure::Read(e)),
                }
            }
            let n = if let Some(file) = r.file().filter(|_| range) {
                if done >= src_meta.len() {
                    break;
                }
                let most = extent_end.min(src_meta.len()) - done;
                if let Some(n) =
                    kernel::copy_slice(file, w, most).map_err(Failure::Write)?
                {
                    n
                } else {
                    range = false;
                    continue;
                }
            } else {
                let read = r.read_upto(buffer, p.cancel, extent_end - done);
                if cancelled(p) {
                    break;
                }
                let n = read.map_err(Failure::Read)?;
                if n == 0 {
                    break;
                }
                write_chunk(w, &buffer[..n], done, prefix.as_deref_mut()).map_err(Failure::Write)?;
                n
            };
            #[cfg(test)]
            durable::test_log("write-dest");
            #[cfg(test)]
            if CANCEL_AFTER_WRITE.with(|v| v.get()) {
                p.cancel.store(true, Ordering::Relaxed);
            }
            done += n as u64;
            if !durable {
                report_bytes(p, done, total);
            } else {
                // Pipelined writeback: slice k starts with WRITE alone, then slice k-1 waits and reports.
                loop {
                    let next = inflight.map(|(off, len)| off + len).unwrap_or(confirmed);
                    let len = next_slice_len(inflight.map(|(_, len)| len));
                    if !slicing || done < next + len {
                        break;
                    }
                    let synced = durable::sync_range_write(w, next, len).and_then(|()| {
                        if let Some((off, bytes)) = inflight {
                            durable::sync_range(w, off, bytes)?;
                            confirmed = off + bytes;
                            report_bytes(p, confirmed, total);
                        }
                        Ok(())
                    });
                    if let Err(e) = synced {
                        if durable::range_unsupported(&e) {
                            slicing = false;
                            inflight = None;
                            break;
                        }
                        return Err(Failure::Sync(e));
                    }
                    inflight = Some((next, len));
                }
            }
        }
        // A hole at the end has no data to write, so the copy takes the source's length instead.
        if !cancelled(p) && sparse && done < src_meta.len() {
            if let Err(e) = w.set_len(src_meta.len()) {
                return Err(Failure::Write(e));
            }
            done = src_meta.len();
            if let Some(prefix) = prefix {
                prefix.len = done;
            }
            if !durable {
                report_landed(p, dst, done, total);
            }
        }

        Ok((done, inflight.is_some()))
    }
}

#[cfg(test)]
pub(super) fn test_uses_stream() -> bool {
    FORCE_STREAM.with(|v| v.get())
        || CANCEL_AFTER_WRITE.with(|v| v.get())
        || TEST_WRITE_FAILURE.with(|v| v.borrow().is_some())
}

#[cfg(not(test))]
pub(super) fn test_uses_stream() -> bool {
    false
}

pub(super) fn report_bytes(p: &mut Progress, done: u64, total: u64) {
    let (reported, against) = match p.tree {
        Some(carried) => (carried + done, 0),
        None => (done, total),
    };
    (p.on_bytes)(reported, against);
}
