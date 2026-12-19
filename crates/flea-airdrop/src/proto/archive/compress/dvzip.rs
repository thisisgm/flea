use super::*;

/// DVZ-1: chunks of a 4-byte BE length and that many bytes of one complete
/// zlib stream, until the body ends; or, with the length's top bit set, that
/// many bytes stored as they are.
#[derive(Debug)]
pub struct DvZipDecoder {
    max_chunk: u32,
    state: DvState,
    len: Vec<u8>,
    inflate: Decompress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DvState {
    Length,
    Chunk { left: u64 },
    Stored { left: u64 },
}

/// DVZ-1: a chunk length's top bit marks a stored chunk.
pub(super) const STORED: u32 = 0x8000_0000;

impl DvZipDecoder {
    pub fn new(max_chunk: u32) -> Self {
        DvZipDecoder {
            max_chunk,
            state: DvState::Length,
            len: Vec::with_capacity(4),
            inflate: Decompress::new(true),
        }
    }

    pub(super) fn at_boundary(&self) -> bool {
        self.state == DvState::Length && self.len.is_empty()
    }

    pub(super) fn decode(&mut self, input: &[u8], out: &mut [u8]) -> Result<Progress, Error> {
        let mut consumed = 0;
        loop {
            let rest = &input[consumed..];
            match self.state {
                DvState::Length => {
                    let n = rest.len().min(4 - self.len.len());
                    self.len.extend_from_slice(&rest[..n]);
                    consumed += n;
                    if self.len.len() < 4 {
                        return Ok(Progress {
                            consumed,
                            produced: 0,
                        });
                    }
                    let raw = u32::from_be_bytes(self.len[..].try_into().unwrap());
                    self.len.clear();
                    let len = raw & !STORED;
                    // DVZ-3: no empty chunks, none past the limit.
                    if len == 0 || len > self.max_chunk {
                        return Err(Error::DvZip("bad chunk length"));
                    }
                    if raw & STORED != 0 {
                        self.state = DvState::Stored { left: len as u64 };
                    } else {
                        self.state = DvState::Chunk { left: len as u64 };
                        self.inflate.reset(true);
                    }
                }
                DvState::Stored { left } => {
                    let n = (rest.len() as u64).min(left).min(out.len() as u64) as usize;
                    out[..n].copy_from_slice(&rest[..n]);
                    consumed += n;
                    let left = left - n as u64;
                    self.state = if left == 0 {
                        DvState::Length
                    } else {
                        DvState::Stored { left }
                    };
                    if n > 0 || rest.is_empty() || out.is_empty() {
                        return Ok(Progress {
                            consumed,
                            produced: n,
                        });
                    }
                }
                DvState::Chunk { left } => {
                    let feed = &rest[..(rest.len() as u64).min(left) as usize];
                    let (in_before, out_before) =
                        (self.inflate.total_in(), self.inflate.total_out());
                    let status = self
                        .inflate
                        .decompress(feed, out, FlushDecompress::None)
                        .map_err(|e| Error::Deflate(e.to_string()))?;
                    let used = (self.inflate.total_in() - in_before) as usize;
                    let produced = (self.inflate.total_out() - out_before) as usize;
                    consumed += used;
                    let left = left - used as u64;
                    self.state = DvState::Chunk { left };
                    if status == Status::StreamEnd {
                        // DVZ-3: the zlib stream must fill the chunk exactly.
                        if left != 0 {
                            return Err(Error::DvZip("data after the chunk's zlib stream"));
                        }
                        self.state = DvState::Length;
                        if produced > 0 {
                            return Ok(Progress { consumed, produced });
                        }
                        continue;
                    }
                    if produced == 0 && used == 0 && (left == 0 || !feed.is_empty()) {
                        return Err(Error::DvZip("chunk is not one complete zlib stream"));
                    }
                    return Ok(Progress { consumed, produced });
                }
            }
        }
    }
}

/// Compresses an archive as it's written. `write` and `finish` return the
/// compressed bytes produced so far.
pub struct Encoder {
    kind: EncoderKind,
}

enum EncoderKind {
    Gzip(flate2::write::GzEncoder<Vec<u8>>),
    DvZip { piece: Vec<u8>, level: Compression },
}

impl Encoder {
    pub fn new(kind: Compressor, level: Compression) -> Self {
        let kind = match kind {
            Compressor::Gzip => EncoderKind::Gzip(flate2::write::GzEncoder::new(Vec::new(), level)),
            Compressor::DvZip => EncoderKind::DvZip {
                piece: Vec::with_capacity(DVZIP_PIECE),
                level,
            },
        };
        Encoder { kind }
    }

    pub fn write(&mut self, mut data: &[u8]) -> Vec<u8> {
        match &mut self.kind {
            EncoderKind::Gzip(gz) => {
                gz.write_all(data).expect("writing to a Vec can't fail");
                std::mem::take(gz.get_mut())
            }
            EncoderKind::DvZip { piece, level } => {
                let mut out = Vec::new();
                while !data.is_empty() {
                    let n = data.len().min(DVZIP_PIECE - piece.len());
                    piece.extend_from_slice(&data[..n]);
                    data = &data[n..];
                    if piece.len() == DVZIP_PIECE {
                        out.extend(dvzip_chunk(piece, *level));
                        piece.clear();
                    }
                }
                out
            }
        }
    }

    pub fn finish(self) -> Vec<u8> {
        match self.kind {
            EncoderKind::Gzip(gz) => gz.finish().expect("writing to a Vec can't fail"),
            EncoderKind::DvZip { piece, level } if !piece.is_empty() => dvzip_chunk(&piece, level),
            EncoderKind::DvZip { .. } => Vec::new(),
        }
    }
}

/// One DVZip chunk: a length, then `piece` as its own zlib stream (DVZ-2).
pub fn dvzip_chunk(piece: &[u8], level: Compression) -> Vec<u8> {
    let mut z = Compress::new(level, true);
    let mut out = vec![0; 4];
    out.reserve(piece.len() + 64);
    loop {
        let before = z.total_in() as usize;
        let status = z
            .compress_vec(&piece[before..], &mut out, FlushCompress::Finish)
            .expect("compressing into a Vec can't fail");
        if status == Status::StreamEnd {
            break;
        }
        out.reserve(out.capacity().max(64));
    }
    let len = (out.len() - 4) as u32;
    out[..4].copy_from_slice(&len.to_be_bytes());
    out
}
