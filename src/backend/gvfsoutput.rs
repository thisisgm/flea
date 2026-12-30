// GIO supplies bytes on stdout. Only Flea opens and writes the destination descriptor.
use crate::backend::{copystage::Stage, undo::ItemIdentity};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::os::unix::fs::FileExt;

pub(super) struct Download {
    digest: Sha256,
    done: u64,
    expected: u64,
}

impl Download {
    pub(super) fn new(expected: u64) -> Self {
        Self { digest: Sha256::new(), done: 0, expected }
    }

    pub(super) fn write(&mut self, file: &mut File, mut bytes: &[u8]) -> io::Result<u64> {
        if bytes.len() as u64 > self.expected - self.done {
            return Err(io::Error::other("gio returned more bytes than the source length"));
        }
        while !bytes.is_empty() {
            match file.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.digest.update(&bytes[..n]);
                    self.done += n as u64;
                    bytes = &bytes[n..];
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(self.done)
    }

    // A second writer can still reach the named stage, even from another NFS client.
    // Check what the held file contains and what the name points to before using either.
    pub(super) fn verify(self, stage: &Stage, file: &File) -> Option<Metadata> {
        let meta = file.metadata().ok()?;
        if meta.len() != self.done || !stage.still_written(Some(&meta)) {
            return None;
        }
        let mut digest = Sha256::new();
        let mut buf = [0; 64 * 1024];
        let mut at = 0;
        while at < self.done {
            let n = (self.done - at).min(buf.len() as u64) as usize;
            file.read_exact_at(&mut buf[..n], at).ok()?;
            digest.update(&buf[..n]);
            at += n as u64;
        }
        let now = file.metadata().ok()?;
        if digest.finalize() == self.digest.finalize()
            && ItemIdentity::record(&meta).unchanged_for_move(&ItemIdentity::record(&now))
            && stage.still_written(Some(&meta))
        {
            Some(meta)
        } else {
            None
        }
    }
}
