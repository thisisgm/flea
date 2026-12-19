use super::*;

/// Parses a `bplist00` document.
pub fn from_bytes(bytes: &[u8], limits: &Limits) -> Result<Value, Error> {
    if bytes.len() > limits.max_size {
        return Err(Error::TooLarge);
    }
    if bytes.len() < MAGIC.len() || &bytes[..MAGIC.len()] != MAGIC {
        return Err(Error::NotBplist00);
    }
    if bytes.len() < MAGIC.len() + 1 + TRAILER {
        return Err(Error::Malformed("too short"));
    }
    let trailer = &bytes[bytes.len() - TRAILER..];
    let offset_size = trailer[6] as usize;
    let ref_size = trailer[7] as usize;
    let num_objects = be_u64(&trailer[8..16]);
    let top_object = be_u64(&trailer[16..24]);
    let table_offset = be_u64(&trailer[24..32]);
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) {
        return Err(Error::Malformed("bad trailer sizes"));
    }
    let body_end = (bytes.len() - TRAILER) as u64;
    if num_objects == 0 || top_object >= num_objects {
        return Err(Error::Malformed("bad object count"));
    }
    // The table holds `num_objects` offsets and sits between the objects
    // and the trailer.
    let table_len = num_objects
        .checked_mul(offset_size as u64)
        .ok_or(Error::Malformed("offset table overflows"))?;
    if table_offset <= MAGIC.len() as u64
        || table_offset
            .checked_add(table_len)
            .is_none_or(|end| end > body_end)
    {
        return Err(Error::Malformed("offset table out of range"));
    }
    let mut reader = Reader {
        bytes,
        offset_size,
        ref_size,
        num_objects: num_objects as usize,
        table_offset: table_offset as usize,
        limits,
        values: 0,
        bytes_out: 0,
        path: Vec::new(),
    };
    reader.object(top_object as usize)
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    num_objects: usize,
    table_offset: usize,
    limits: &'a Limits,
    values: usize,
    /// Bytes of data and string content produced so far.
    bytes_out: usize,
    /// Objects on the path from the top-level value, for cycle detection.
    path: Vec<usize>,
}

impl<'a> Reader<'a> {
    pub(super) fn object(&mut self, index: usize) -> Result<Value, Error> {
        self.values += 1;
        if self.values > self.limits.max_values {
            return Err(Error::TooManyValues);
        }
        let at = self.table_offset + index * self.offset_size;
        let offset = be_u64(&self.bytes[at..at + self.offset_size]);
        if offset < MAGIC.len() as u64 || offset >= self.table_offset as u64 {
            return Err(Error::Malformed("object offset out of range"));
        }
        let offset = offset as usize;
        let marker = self.bytes[offset];
        let (kind, info) = (marker >> 4, marker & 0x0f);
        let pos = offset + 1;
        match kind {
            0x0 => match info {
                0x8 => Ok(Value::Bool(false)),
                0x9 => Ok(Value::Bool(true)),
                _ => Err(Error::Malformed("unsupported singleton")),
            },
            0x1 => {
                let n = 1usize << info;
                let raw = self.slice(pos, n)?;
                match n {
                    1 | 2 | 4 => Ok(Value::Integer(be_u64(raw) as i64)),
                    8 => Ok(Value::Integer(be_u64(raw) as i64)),
                    // Writers use 16 bytes for unsigned values above i64::MAX.
                    16 if raw[..8].iter().all(|&b| b == 0) => i64::try_from(be_u64(&raw[8..]))
                        .map(Value::Integer)
                        .map_err(|_| Error::Malformed("integer out of range")),
                    _ => Err(Error::Malformed("integer out of range")),
                }
            }
            0x2 => match info {
                2 => Ok(Value::Real(
                    f32::from_be_bytes(self.slice(pos, 4)?.try_into().unwrap()) as f64,
                )),
                3 => Ok(Value::Real(f64::from_be_bytes(
                    self.slice(pos, 8)?.try_into().unwrap(),
                ))),
                _ => Err(Error::Malformed("bad real size")),
            },
            0x3 if info == 3 => Ok(Value::Date(f64::from_be_bytes(
                self.slice(pos, 8)?.try_into().unwrap(),
            ))),
            0x4 => {
                let (len, pos) = self.length(info, pos)?;
                let raw = self.slice(pos, len)?;
                self.produce(raw.len())?;
                Ok(Value::Data(raw.to_vec()))
            }
            0x5 => {
                let (len, pos) = self.length(info, pos)?;
                let raw = self.slice(pos, len)?;
                self.produce(raw.len())?;
                if !raw.is_ascii() {
                    return Err(Error::Malformed("non-ASCII byte in ASCII string"));
                }
                Ok(Value::String(String::from_utf8(raw.to_vec()).unwrap()))
            }
            0x6 => {
                let (units, pos) = self.length(info, pos)?;
                let len = units
                    .checked_mul(2)
                    .ok_or(Error::Malformed("string too long"))?;
                let raw = self.slice(pos, len)?;
                // A UTF-16 unit becomes at most 3 bytes of UTF-8.
                self.produce(units.saturating_mul(3))?;
                let units = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_be_bytes(c));
                char::decode_utf16(units)
                    .collect::<Result<String, _>>()
                    .map(Value::String)
                    .map_err(|_| Error::Malformed("invalid UTF-16"))
            }
            0x8 => {
                let raw = self.slice(pos, info as usize + 1)?;
                if raw.len() > 8 {
                    return Err(Error::Malformed("UID too large"));
                }
                Ok(Value::Uid(be_u64(raw)))
            }
            0xa => {
                let (count, pos) = self.length(info, pos)?;
                let refs = self.refs(pos, count)?;
                self.enter(index)?;
                let mut items = Vec::with_capacity(count.min(1024));
                for r in refs {
                    items.push(self.object(r)?);
                }
                self.path.pop();
                Ok(Value::Array(items))
            }
            0xd => {
                let (count, pos) = self.length(info, pos)?;
                let keys = self.refs(pos, count)?;
                let values = self.refs(pos + count * self.ref_size, count)?;
                self.enter(index)?;
                let mut dict = Dict::new();
                for (k, v) in keys.into_iter().zip(values) {
                    let Value::String(key) = self.object(k)? else {
                        return Err(Error::Malformed("dictionary key is not a string"));
                    };
                    let value = self.object(v)?;
                    if dict.insert(key, value).is_some() {
                        return Err(Error::Malformed("duplicate dictionary key"));
                    }
                }
                self.path.pop();
                Ok(Value::Dict(dict))
            }
            _ => Err(Error::Malformed("unsupported object type")),
        }
    }

    /// Counts `len` bytes against the output budget.
    pub(super) fn produce(&mut self, len: usize) -> Result<(), Error> {
        self.bytes_out = self.bytes_out.saturating_add(len);
        if self.bytes_out > self.limits.max_bytes {
            return Err(Error::TooManyBytes);
        }
        Ok(())
    }

    pub(super) fn enter(&mut self, index: usize) -> Result<(), Error> {
        if self.path.contains(&index) {
            return Err(Error::Cycle);
        }
        if self.path.len() + 1 > self.limits.max_depth {
            return Err(Error::TooDeep);
        }
        self.path.push(index);
        Ok(())
    }

    /// Objects end where the offset table starts.
    pub(super) fn slice(&self, pos: usize, len: usize) -> Result<&'a [u8], Error> {
        pos.checked_add(len)
            .filter(|&end| end <= self.table_offset)
            .map(|end| &self.bytes[pos..end])
            .ok_or(Error::Malformed("object runs past the end"))
    }

    /// A length nibble of 0xF means an integer object follows with the length.
    pub(super) fn length(&self, info: u8, pos: usize) -> Result<(usize, usize), Error> {
        if info != 0x0f {
            return Ok((info as usize, pos));
        }
        let marker = *self.slice(pos, 1)?.first().unwrap();
        if marker >> 4 != 0x1 || marker & 0x0f > 3 {
            return Err(Error::Malformed("bad length"));
        }
        let n = 1usize << (marker & 0x0f);
        let len = be_u64(self.slice(pos + 1, n)?);
        // No length can exceed the input it's read from.
        if len > self.bytes.len() as u64 {
            return Err(Error::Malformed("length runs past the end"));
        }
        Ok((len as usize, pos + 1 + n))
    }

    pub(super) fn refs(&self, pos: usize, count: usize) -> Result<Vec<usize>, Error> {
        let len = count
            .checked_mul(self.ref_size)
            .ok_or(Error::Malformed("too many references"))?;
        self.slice(pos, len)?
            .chunks_exact(self.ref_size)
            .map(|r| {
                let r = be_u64(r);
                if r < self.num_objects as u64 {
                    Ok(r as usize)
                } else {
                    Err(Error::Malformed("reference out of range"))
                }
            })
            .collect()
    }
}

fn be_u64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |acc, &b| acc << 8 | b as u64)
}
