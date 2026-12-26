// A video worker's bare PNG, held in memory until it is stamped, so the cache disk takes one write instead of a write, a read and a rewrite.
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::os::fd::{FromRawFd, RawFd};
use std::os::raw::{c_char, c_int, c_uint};

// memfd_create(2): closed by every exec, and never runnable; a kernel older than 6.3 refuses the second flag.
const MFD_CLOEXEC: c_uint = 1;
const MFD_NOEXEC_SEAL: c_uint = 8;
const LOG_TAIL: u64 = 8192;

unsafe extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
}

pub(crate) struct Memory(File);

impl Memory {
    pub(crate) fn new() -> Option<Self> {
        let fd = [MFD_CLOEXEC | MFD_NOEXEC_SEAL, MFD_CLOEXEC]
            .into_iter()
            // SAFETY: the name is a live C string, and the call makes a descriptor nothing else owns.
            .map(|flags| unsafe { memfd_create(c"flea-thumbnail".as_ptr(), flags) })
            .find(|fd: &RawFd| *fd >= 0)?;
        // SAFETY: fd was just returned to this caller alone.
        Some(Self(unsafe { File::from_raw_fd(fd) }))
    }

    pub(crate) fn file(&self) -> &File {
        &self.0
    }

    // The last line of a log, read from no more than its last few KiB, so a writer that is still there cannot keep this going.
    pub(crate) fn last_line(&self) -> String {
        let mut file = &self.0;
        let end = file.seek(SeekFrom::End(0)).unwrap_or(0);
        let _ = file.seek(SeekFrom::Start(end.saturating_sub(LOG_TAIL)));
        super::super::model3dreq::drain(file.take(LOG_TAIL))
    }

    // A decoder's output is untrusted, so one past `limit` is refused, as regfile::read_bytes refuses it on disk.
    pub(crate) fn into_png(self, limit: usize) -> Result<Vec<u8>> {
        let mut file = self.0;
        file.rewind()?;
        let mut png = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut png)?;
        if png.len() > limit {
            return Err(Error::new(ErrorKind::InvalidData, "too large a thumbnail"));
        }
        Ok(png)
    }
}
