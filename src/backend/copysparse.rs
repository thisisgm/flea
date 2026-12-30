// Hash logical data blocks, so different allocation boundaries still prove the same bytes.
use super::{CHUNK, Check, hasher, read_exact_at};
use crate::backend::copyread::data_extent;
use ring::digest::{Context, Digest};
use std::fs::File;
use std::io;

static ZERO: [u8; CHUNK] = [0; CHUNK];

pub(in crate::backend::copyfile) struct Sparse {
    digest: Context,
    partial: Box<[u8]>,
    base: Option<u64>,
}

impl Sparse {
    pub(in crate::backend::copyfile) fn new() -> Self {
        Self { digest: hasher(), partial: vec![0; CHUNK].into_boxed_slice(), base: None }
    }

    pub(in crate::backend::copyfile) fn update(&mut self, mut offset: u64, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let at = (offset % CHUNK as u64) as usize;
            let base = offset - at as u64;
            if self.base.is_some_and(|pending| pending != base) {
                self.flush(CHUNK);
            }
            let n = bytes.len().min(CHUNK - at);
            if n == CHUNK {
                hash_block(&mut self.digest, base, &bytes[..n]);
            } else {
                self.base = Some(base);
                self.partial[at..at + n].copy_from_slice(&bytes[..n]);
            }
            offset += n as u64;
            bytes = &bytes[n..];
        }
    }

    fn flush(&mut self, n: usize) {
        if let Some(base) = self.base.take() {
            hash_block(&mut self.digest, base, &self.partial[..n]);
            self.partial.fill(0);
        }
    }

    pub(in crate::backend::copyfile) fn finish(mut self, len: u64) -> Digest {
        if let Some(base) = self.base {
            self.flush((len - base).min(CHUNK as u64) as usize);
        }
        self.digest.update(&len.to_le_bytes());
        self.digest.finish()
    }
}

fn hash_block(digest: &mut Context, base: u64, data: &[u8]) {
    if data != &ZERO[..data.len()] {
        digest.update(&base.to_le_bytes());
        digest.update(&(data.len() as u64).to_le_bytes());
        digest.update(data);
    }
}

pub(super) fn read(file: &File, len: u64, check: &Check) -> io::Result<Digest> {
    let mut sparse = Sparse::new();
    let mut buf = [0; CHUNK];
    let mut offset = 0;
    while offset < len {
        check.running()?;
        let Some((mut start, end)) = data_extent(file, offset, len)? else { break };
        while start < end {
            let n = (end - start).min(CHUNK as u64) as usize;
            read_exact_at(file, &mut buf[..n], start, check)?;
            sparse.update(start, &buf[..n]);
            start += n as u64;
        }
        offset = end;
    }
    check.running()?;
    Ok(sparse.finish(len))
}
