use super::*;

/// Longest chunk-size line accepted, extensions included.
const MAX_CHUNK_LINE: usize = 1024;

/// Decodes a message body incrementally.
#[derive(Debug, Clone)]
pub struct BodyDecoder {
    state: State,
    /// Most body bytes accepted.
    max: u64,
    total: u64,
    trailer: usize,
    max_trailer: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Length(u64),
    ChunkSize,
    ChunkData(u64),
    ChunkEnd,
    Trailer,
    UntilClose,
    Done,
}

/// The result of one [`BodyDecoder::decode`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Input bytes used, including `data`.
    pub consumed: usize,
    /// Where in the input the body bytes this step decoded are.
    pub data: Range<usize>,
}

impl BodyDecoder {
    /// A decoder for a body of `kind`, failing with [`Error::BodyTooLarge`]
    /// once it holds more than `max` bytes.
    pub fn new(kind: BodyKind, max: u64, limits: &Limits) -> Result<Self, Error> {
        let state = match kind {
            BodyKind::Length(n) if n > max => return Err(Error::BodyTooLarge),
            BodyKind::Length(0) => State::Done,
            BodyKind::Length(n) => State::Length(n),
            BodyKind::Chunked => State::ChunkSize,
            BodyKind::UntilClose => State::UntilClose,
        };
        Ok(BodyDecoder {
            state,
            max,
            total: 0,
            trailer: 0,
            max_trailer: limits.max_head,
        })
    }

    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    /// Body bytes decoded so far.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Decodes from the start of `input`. A step that consumes nothing needs
    /// more input; one with empty `data` may still have made progress through
    /// chunk framing, so callers loop until `consumed` is 0 or the body is
    /// done.
    pub fn decode(&mut self, input: &[u8]) -> Result<Step, Error> {
        let mut pos = 0;
        loop {
            let rest = &input[pos..];
            match self.state {
                State::Done => {
                    return Ok(Step {
                        consumed: pos,
                        data: pos..pos,
                    });
                }
                State::Length(left) | State::ChunkData(left) => {
                    let n = (rest.len() as u64).min(left) as usize;
                    if n == 0 {
                        return Ok(Step {
                            consumed: pos,
                            data: pos..pos,
                        });
                    }
                    self.add(n)?;
                    let left = left - n as u64;
                    self.state = match self.state {
                        State::Length(_) if left == 0 => State::Done,
                        State::Length(_) => State::Length(left),
                        _ if left == 0 => State::ChunkEnd,
                        _ => State::ChunkData(left),
                    };
                    return Ok(Step {
                        consumed: pos + n,
                        data: pos..pos + n,
                    });
                }
                State::UntilClose => {
                    self.add(rest.len())?;
                    return Ok(Step {
                        consumed: input.len(),
                        data: pos..input.len(),
                    });
                }
                State::ChunkSize => {
                    let Some(line) = line(rest, MAX_CHUNK_LINE)? else {
                        return Ok(Step {
                            consumed: pos,
                            data: pos..pos,
                        });
                    };
                    let size = chunk_size(line)?;
                    pos += line.len() + 2;
                    if size > self.max - self.total {
                        return Err(Error::BodyTooLarge);
                    }
                    self.state = if size == 0 {
                        State::Trailer
                    } else {
                        State::ChunkData(size)
                    };
                }
                State::ChunkEnd => {
                    if rest.len() < 2 {
                        return Ok(Step {
                            consumed: pos,
                            data: pos..pos,
                        });
                    }
                    if &rest[..2] != b"\r\n" {
                        return Err(Error::Malformed("chunk data not followed by CRLF"));
                    }
                    pos += 2;
                    self.state = State::ChunkSize;
                }
                State::Trailer => {
                    // The final CRLF may take the count 2 past the cap.
                    let left = self.max_trailer.saturating_sub(self.trailer);
                    let Some(line) = line(rest, left)? else {
                        return Ok(Step {
                            consumed: pos,
                            data: pos..pos,
                        });
                    };
                    self.trailer += line.len() + 2;
                    pos += line.len() + 2;
                    if line.is_empty() {
                        self.state = State::Done;
                    } else {
                        parse_field(line)?;
                    }
                }
            }
        }
    }

    /// Called when the connection ends: fine only for a body that runs until
    /// close or is already complete.
    pub fn finish(&mut self) -> Result<(), Error> {
        match self.state {
            State::Done => Ok(()),
            State::UntilClose => {
                self.state = State::Done;
                Ok(())
            }
            _ => Err(Error::Truncated),
        }
    }

    /// Counts `n` more body bytes. The total never passes `max`, so the
    /// decoder stays consistent after it fails.
    pub(super) fn add(&mut self, n: usize) -> Result<(), Error> {
        let total = self.total + n as u64;
        if total > self.max {
            return Err(Error::BodyTooLarge);
        }
        self.total = total;
        Ok(())
    }
}

/// A CRLF-terminated line at the start of `input`, without the CRLF.
pub(super) fn line(input: &[u8], max: usize) -> Result<Option<&[u8]>, Error> {
    let window = &input[..input.len().min(max + 2)];
    match window.iter().position(|&b| b == b'\n') {
        Some(i) if i > 0 && window[i - 1] == b'\r' => {
            let line = &window[..i - 1];
            if line.contains(&b'\r') {
                return Err(Error::Malformed("bare CR"));
            }
            Ok(Some(line))
        }
        Some(_) => Err(Error::Malformed("bare LF")),
        None if input.len() >= max + 2 => Err(Error::HeadTooLarge),
        None => Ok(None),
    }
}

/// `chunk-size [ BWS ";" chunk-ext ]`: 1-16 hex digits, nothing else before
/// the extensions.
fn chunk_size(line: &[u8]) -> Result<u64, Error> {
    let digits = line.iter().take_while(|b| b.is_ascii_hexdigit()).count();
    if digits == 0 || digits > 16 {
        return Err(Error::Malformed("bad chunk size"));
    }
    let ext = line[digits..].trim_ascii_start();
    if !(ext.is_empty() || ext[0] == b';') || ext.iter().any(|&b| b < 0x20 && b != b'\t') {
        return Err(Error::Malformed("bad chunk size"));
    }
    u64::from_str_radix(text(&line[..digits])?, 16).map_err(|_| Error::Malformed("bad chunk size"))
}
