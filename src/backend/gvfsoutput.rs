// GIO supplies bytes on stdout. Only Flea opens and writes the destination descriptor.
use super::super::proof::{hasher, Proof};
use ring::digest::Context;
use std::fs::File;
use std::io::{self, Write};

pub(super) struct Download {
    digest: Context,
    done: u64,
    expected: u64,
}

impl Download {
    pub(super) fn new(expected: u64) -> Self {
        Self { digest: hasher(), done: 0, expected }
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

    pub(super) fn proof(self) -> Proof {
        Proof::new(self.done, self.digest)
    }
}
