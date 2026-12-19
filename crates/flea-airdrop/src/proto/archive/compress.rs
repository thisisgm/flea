//! The two `/Upload` compressions: gzip (`application/x-cpio`) and DVZip
//! (`application/x-dvzip`, DVZ-1-3). Decoders are push-based and write into a
//! caller's buffer, so output per call is bounded however well the input
//! compresses.

use std::fmt;
use std::io::Write;

use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};

/// DVZ-2: senders compress 64 KiB pieces.
pub const DVZIP_PIECE: usize = 0x10000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Gzip(&'static str),
    DvZip(&'static str),
    Deflate(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Gzip(what) => write!(f, "bad gzip stream: {what}"),
            Error::DvZip(what) => write!(f, "bad DVZip stream: {what}"),
            Error::Deflate(e) => write!(f, "bad deflate data: {e}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compressor {
    Gzip,
    DvZip,
}

impl Compressor {
    pub fn content_type(self) -> &'static str {
        match self {
            Compressor::Gzip => "application/x-cpio",
            Compressor::DvZip => "application/x-dvzip",
        }
    }

    /// UP-1: the compression a `Content-Type` names.
    pub fn from_content_type(value: &str) -> Option<Self> {
        let essence = value.split(';').next().unwrap().trim();
        if essence.eq_ignore_ascii_case("application/x-cpio") {
            Some(Compressor::Gzip)
        } else if essence.eq_ignore_ascii_case("application/x-dvzip") {
            Some(Compressor::DvZip)
        } else {
            None
        }
    }
}

/// Bytes moved by one decode call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub consumed: usize,
    pub produced: usize,
}

#[derive(Debug)]
pub enum Decoder {
    Gzip(GzipDecoder),
    DvZip(DvZipDecoder),
}

impl Decoder {
    pub fn new(kind: Compressor, max_dvzip_chunk: u32) -> Self {
        match kind {
            Compressor::Gzip => Decoder::Gzip(GzipDecoder::new()),
            Compressor::DvZip => Decoder::DvZip(DvZipDecoder::new(max_dvzip_chunk)),
        }
    }

    /// Decodes from `input` into `out`, which must not be empty. A call that
    /// moves nothing needs more input.
    pub fn decode(&mut self, input: &[u8], out: &mut [u8]) -> Result<Progress, Error> {
        match self {
            Decoder::Gzip(d) => d.decode(input, out),
            Decoder::DvZip(d) => d.decode(input, out),
        }
    }

    /// Whether the stream could end here: between gzip members or DVZip
    /// chunks.
    pub fn at_boundary(&self) -> bool {
        match self {
            Decoder::Gzip(d) => d.at_boundary(),
            Decoder::DvZip(d) => d.at_boundary(),
        }
    }
}

/// Longest gzip member header accepted. FEXTRA, FNAME and FCOMMENT make it
/// variable; real ones are a few dozen bytes.
const MAX_GZIP_HEADER: usize = 4096;

/// RFC 1952. Concatenated members decode as one stream.
#[derive(Debug)]
pub struct GzipDecoder {
    state: GzState,
    buf: Vec<u8>,
    inflate: Decompress,
    crc: Crc,
    /// Whether at least one member has finished.
    members: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GzState {
    Header,
    Deflate,
    Trailer,
}

impl Default for GzipDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl GzipDecoder {
    pub fn new() -> Self {
        GzipDecoder {
            state: GzState::Header,
            buf: Vec::new(),
            inflate: Decompress::new(false),
            crc: Crc::new(),
            members: 0,
        }
    }

    fn at_boundary(&self) -> bool {
        self.members > 0 && self.state == GzState::Header && self.buf.is_empty()
    }

    fn decode(&mut self, input: &[u8], out: &mut [u8]) -> Result<Progress, Error> {
        let mut consumed = 0;
        loop {
            let rest = &input[consumed..];
            match self.state {
                GzState::Header => {
                    let n = rest.len().min(MAX_GZIP_HEADER - self.buf.len());
                    let before = self.buf.len();
                    self.buf.extend_from_slice(&rest[..n]);
                    match gzip_header_len(&self.buf)? {
                        Some(len) => {
                            consumed += len - before;
                            self.buf.clear();
                            self.state = GzState::Deflate;
                            self.inflate.reset(false);
                            self.crc.reset();
                        }
                        None if self.buf.len() >= MAX_GZIP_HEADER => {
                            return Err(Error::Gzip("header too long"));
                        }
                        None => {
                            return Ok(Progress {
                                consumed: consumed + n,
                                produced: 0,
                            });
                        }
                    }
                }
                GzState::Deflate => {
                    let (in_before, out_before) =
                        (self.inflate.total_in(), self.inflate.total_out());
                    let status = self
                        .inflate
                        .decompress(rest, out, FlushDecompress::None)
                        .map_err(|e| Error::Deflate(e.to_string()))?;
                    let used = (self.inflate.total_in() - in_before) as usize;
                    let produced = (self.inflate.total_out() - out_before) as usize;
                    self.crc.update(&out[..produced]);
                    consumed += used;
                    if status == Status::StreamEnd {
                        self.state = GzState::Trailer;
                        if produced > 0 {
                            return Ok(Progress { consumed, produced });
                        }
                        continue;
                    }
                    if used == 0 && produced == 0 && !rest.is_empty() {
                        return Err(Error::Gzip("deflate stream stalled"));
                    }
                    return Ok(Progress { consumed, produced });
                }
                GzState::Trailer => {
                    let n = rest.len().min(8 - self.buf.len());
                    self.buf.extend_from_slice(&rest[..n]);
                    consumed += n;
                    if self.buf.len() < 8 {
                        return Ok(Progress {
                            consumed,
                            produced: 0,
                        });
                    }
                    let crc = u32::from_le_bytes(self.buf[..4].try_into().unwrap());
                    let size = u32::from_le_bytes(self.buf[4..].try_into().unwrap());
                    if crc != self.crc.sum() || size != self.crc.amount() {
                        return Err(Error::Gzip("checksum mismatch"));
                    }
                    self.buf.clear();
                    self.members += 1;
                    self.state = GzState::Header;
                    if consumed == input.len() {
                        return Ok(Progress {
                            consumed,
                            produced: 0,
                        });
                    }
                }
            }
        }
    }
}

/// The length of the gzip header at the start of `buf`, once it's complete.
fn gzip_header_len(buf: &[u8]) -> Result<Option<usize>, Error> {
    const FHCRC: u8 = 2;
    const FEXTRA: u8 = 4;
    const FNAME: u8 = 8;
    const FCOMMENT: u8 = 16;
    if buf.len() >= 2 && buf[..2] != [0x1f, 0x8b] {
        return Err(Error::Gzip("bad magic"));
    }
    if buf.len() >= 3 && buf[2] != 8 {
        return Err(Error::Gzip("not deflate"));
    }
    if buf.len() < 10 {
        return Ok(None);
    }
    let flags = buf[3];
    if flags & 0xe0 != 0 {
        return Err(Error::Gzip("reserved flags set"));
    }
    let mut pos = 10;
    if flags & FEXTRA != 0 {
        let Some(len) = buf.get(pos..pos + 2) else {
            return Ok(None);
        };
        pos += 2 + u16::from_le_bytes([len[0], len[1]]) as usize;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            let Some(end) = buf.get(pos..).and_then(|b| b.iter().position(|&c| c == 0)) else {
                return Ok(None);
            };
            pos += end + 1;
        }
    }
    if flags & FHCRC != 0 {
        pos += 2;
    }
    Ok((buf.len() >= pos).then_some(pos))
}

#[cfg(test)]
pub(super) mod tests;

mod dvzip;
#[cfg(test)]
use dvzip::STORED;
pub use dvzip::{dvzip_chunk, DvZipDecoder, Encoder};
