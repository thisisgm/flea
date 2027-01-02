// Single-buffer reader for RAW container walks: shares one 4 KiB window across header and SOF reads.
use super::{BLOB_BUDGET, HEADER_BUDGET, MAX_BLOB, SOF_BUDGET};
use crate::backend::regfile::{open_if_regular_with_meta, open_regular};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const BUF_LEN: usize = 4_096;
// Caps total speculative read-ahead across header misses so hostile alternating offsets stay bounded.
const EXTRA_BUDGET: usize = HEADER_BUDGET / 2;

fn read_direct(file: &mut File, pos: &mut Option<u64>, off: u64, dst: &mut [u8]) -> std::io::Result<()> {
    if dst.is_empty() {
        return Ok(());
    }
    if *pos != Some(off) {
        file.seek(SeekFrom::Start(off))?;
        *pos = Some(off);
    }
    match file.read_exact(dst) {
        Ok(()) => { *pos = off.checked_add(dst.len() as u64); Ok(()) }
        Err(e) => { *pos = None; Err(e) }
    }
}

pub(crate) struct Ctx {
    file: File,
    pub len: u64,
    budget: usize,
    extra_left: usize,
    blob_left: usize,
    pub(crate) sof_left: usize,
    buf: Vec<u8>,
    buf_off: u64,
    file_pos: Option<u64>,
}

impl Ctx {
    fn from_parts(file: File, len: u64) -> Ctx {
        Ctx {
            file,
            len,
            budget: HEADER_BUDGET,
            extra_left: EXTRA_BUDGET,
            blob_left: BLOB_BUDGET,
            sof_left: SOF_BUDGET,
            buf: Vec::new(),
            buf_off: 0,
            file_pos: Some(0),
        }
    }

    pub(crate) fn open(path: &Path) -> Option<Ctx> {
        let file = open_regular(path)?.into_inner();
        let len = file.metadata().ok()?.len();
        Some(Self::from_parts(file, len))
    }

    /// Opens without following symlinks and verifies the regular file matches expected (dev, ino).
    pub(crate) fn open_verified(path: &Path, expected: (u64, u64)) -> Option<Ctx> {
        let (reg, meta) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW).ok()?;
        if (meta.dev(), meta.ino()) != expected {
            return None;
        }
        Some(Self::from_parts(reg.into_inner(), meta.len()))
    }

    fn buf_range(&self, off: u64, n: usize) -> Option<std::ops::Range<usize>> {
        let end = off.checked_add(n as u64)?;
        let buf_end = self.buf_off.checked_add(self.buf.len() as u64)?;
        (!self.buf.is_empty() && off >= self.buf_off && end <= buf_end).then(|| {
            let start = (off - self.buf_off) as usize;
            start..start + n
        })
    }

    fn fill(&mut self, off: u64, need: usize, cap: usize) -> Option<()> {
        let avail = self.len.checked_sub(off)?.min(MAX_BLOB) as usize;
        if need > avail {
            return None;
        }
        let fetch = need.max(BUF_LEN).min(avail).min(cap.max(need));
        self.buf.resize(fetch, 0);
        if read_direct(&mut self.file, &mut self.file_pos, off, &mut self.buf).is_err() {
            self.buf.clear();
            return None;
        }
        self.buf_off = off;
        Some(())
    }

    // Directory and structure bytes: HEADER_BUDGET still counts logical bytes asked, matching main.
    pub(crate) fn read_at(&mut self, off: u64, n: usize) -> Option<Vec<u8>> {
        if n > self.budget || (n as u64) > MAX_BLOB || off.checked_add(n as u64)? > self.len {
            return None;
        }
        self.budget -= n;
        if n == 0 {
            return Some(Vec::new());
        }
        if let Some(range) = self.buf_range(off, n) {
            return Some(self.buf[range].to_vec());
        }
        let extra = BUF_LEN.saturating_sub(n).min(self.extra_left);
        if n > BUF_LEN || extra == 0 {
            let mut v = vec![0u8; n];
            read_direct(&mut self.file, &mut self.file_pos, off, &mut v).ok()?;
            return Some(v);
        }
        self.fill(off, n, n + extra)?;
        self.extra_left -= self.buf.len().saturating_sub(n);
        Some(self.buf[..n].to_vec())
    }

    // Box payloads and the RAF prefix: bounded by the file, the blob cap and a budget of their own.
    pub(crate) fn read_blob(&mut self, off: u64, n: u64) -> Option<Vec<u8>> {
        if n == 0 || n > MAX_BLOB || n > self.blob_left as u64 || off.checked_add(n)? > self.len {
            return None;
        }
        let len = n as usize;
        self.blob_left -= len;
        if let Some(range) = self.buf_range(off, len) {
            return Some(self.buf[range].to_vec());
        }
        let mut v = vec![0u8; len];
        read_direct(&mut self.file, &mut self.file_pos, off, &mut v).ok()?;
        Some(v)
    }

    // Fills dst from off, copying any buffered prefix first before reading the tail from disk.
    pub(crate) fn read_exact_at(&mut self, off: u64, dst: &mut [u8]) -> std::io::Result<()> {
        let mut done = 0usize;
        let buf_end = self.buf_off.saturating_add(self.buf.len() as u64);
        if !self.buf.is_empty() && off >= self.buf_off && off < buf_end {
            let start = (off - self.buf_off) as usize;
            let take = ((buf_end - off) as usize).min(dst.len());
            dst[..take].copy_from_slice(&self.buf[start..start + take]);
            done = take;
        }
        if done < dst.len() {
            read_direct(&mut self.file, &mut self.file_pos, off + done as u64, &mut dst[done..])?;
        }
        Ok(())
    }

    pub(crate) fn into_file_at(mut self, off: u64) -> std::io::Result<File> {
        if self.file_pos != Some(off) {
            self.file.seek(SeekFrom::Start(off))?;
        }
        Ok(self.file)
    }
}

pub(crate) struct SofReader<'a> {
    ctx: &'a mut Ctx,
    pos: u64,
    end: u64,
}

impl<'a> SofReader<'a> {
    pub(crate) fn new(ctx: &'a mut Ctx, off: u64, span: u64) -> Self {
        Self { ctx, pos: off, end: off + span }
    }
    pub(crate) fn pos(&self) -> u64 { self.pos }
}

impl Read for SofReader<'_> {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        let rem = (self.end - self.pos) as usize;
        if rem == 0 || dst.is_empty() {
            return Ok(0);
        }
        let want = dst.len().min(rem);
        let buf_end = self.ctx.buf_off.saturating_add(self.ctx.buf.len() as u64);
        if self.ctx.buf.is_empty() || self.pos < self.ctx.buf_off || self.pos >= buf_end {
            self.ctx
                .fill(self.pos, 1, rem)
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof"))?;
        }
        let start = (self.pos - self.ctx.buf_off) as usize;
        let take = (self.ctx.buf.len() - start).min(want);
        dst[..take].copy_from_slice(&self.ctx.buf[start..start + take]);
        self.pos += take as u64;
        Ok(take)
    }
}
