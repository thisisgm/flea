use super::*;

pub(super) struct Reader<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) pos: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or(Error("truncated"))?;
        let out = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    pub(super) fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub(super) fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A name, following compression pointers. Pointers must point strictly
    /// backwards, so they can't loop, and the name is capped at 255 bytes.
    pub(super) fn name(&mut self) -> Result<Name, Error> {
        let (name, end) = read_name(self.bytes, self.pos)?;
        self.pos = end;
        Ok(name)
    }

    pub(super) fn record(&mut self) -> Result<Record, Error> {
        let name = self.name()?;
        let rtype = self.u16()?;
        let class = self.u16()?;
        let ttl = self.u32()?;
        let len = self.u16()? as usize;
        let start = self.pos;
        let rdata = self.take(len)?;
        let data = match rtype {
            rtype::PTR => {
                let (target, end) = read_name(self.bytes, start)?;
                if end != start + len {
                    return Err(Error("bad PTR length"));
                }
                RData::Ptr(target)
            }
            rtype::SRV => {
                if len < 7 {
                    return Err(Error("short SRV"));
                }
                let (target, end) = read_name(self.bytes, start + 6)?;
                if end != start + len {
                    return Err(Error("bad SRV length"));
                }
                let at = |i| u16::from_be_bytes([rdata[i], rdata[i + 1]]);
                RData::Srv {
                    priority: at(0),
                    weight: at(2),
                    port: at(4),
                    target,
                }
            }
            rtype::TXT => {
                let mut strings = Vec::new();
                let mut rest = rdata;
                while let Some((&n, tail)) = rest.split_first() {
                    let s = tail.get(..n as usize).ok_or(Error("bad TXT string"))?;
                    if n > 0 {
                        strings.push(s.to_vec());
                    }
                    rest = &tail[n as usize..];
                }
                RData::Txt(strings)
            }
            rtype::AAAA => {
                let octets: [u8; 16] = rdata.try_into().map_err(|_| Error("bad AAAA length"))?;
                RData::Aaaa(Ipv6Addr::from(octets))
            }
            _ => RData::Other(rdata.to_vec()),
        };
        Ok(Record {
            name,
            rtype,
            cache_flush: class & CLASS_TOP != 0,
            ttl,
            data,
        })
    }
}
