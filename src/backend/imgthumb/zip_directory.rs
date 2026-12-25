use super::container::{Input, MAX_ART};
use flea::inflate::{crc32, inflate};
use std::io::{Read, Seek};

const END_SIZE: usize = 22;
const CENTRAL_SIZE: usize = 46;
const LOCAL_SIZE: u64 = 30;
const MAX_DIRECTORY: usize = 4 * 1024 * 1024;

pub(crate) struct Directory {
    pub(crate) entries: Vec<Entry>,
    start: u64,
}

pub(crate) struct Entry {
    pub(crate) name: Vec<u8>,
    made_by: u16,
    flags: u16,
    method: u16,
    crc: u32,
    packed: u64,
    expanded: u64,
    ext_attr: u32,
    local: u64,
}

impl Entry {
    pub(crate) fn is_dir(&self) -> bool {
        self.name.ends_with(b"/")
            || (self.expanded == 0
                && ((self.ext_attr & 0x10 != 0)
                    || ((self.made_by >> 8) == 3
                        && ((self.ext_attr >> 16) & 0o170000) == 0o040000)))
    }
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn le64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn end_record<R: Read + Seek>(input: &mut Input<R>) -> Option<(u64, u64, u64)> {
    // Include the fixed record after the 64 KiB range of possible comment lengths.
    let cap = END_SIZE + usize::from(u16::MAX);
    let tail_start = input.len.saturating_sub(cap as u64);
    let tail = input.bytes(tail_start, (input.len - tail_start) as usize, cap)?;
    let last = tail.len().checked_sub(END_SIZE)?;
    let pos = (0..=last).rev().find(|&i| {
        tail.get(i..i + 4) == Some(b"PK\x05\x06")
            && le16(&tail, i + 20) == u16::try_from(last - i).ok()
    })?;
    let record = &tail[pos..];
    if le32(record, 4)? != 0 || le16(record, 8)? != le16(record, 10)? {
        return None;
    }
    let end = tail_start + pos as u64;
    let count = le16(record, 10)?;
    let size = le32(record, 12)?;
    let start = le32(record, 16)?;
    let locator = end.checked_sub(20).and_then(|at| input.array::<20>(at));
    if let Some(locator) = locator.filter(|data| &data[..4] == b"PK\x06\x07") {
        let offset = le64(&locator, 8)?;
        let record = input.array::<56>(offset)?;
        let directory_end = end.checked_sub(20)?;
        let body_len = le64(&record, 4)?;
        if le32(&locator, 4)? != 0 || le32(&locator, 16)? != 1
            || &record[..4] != b"PK\x06\x06" || body_len < 44
            || offset.checked_add(12)?.checked_add(body_len)? != directory_end
            || le64(&record, 16)? != 0 || le64(&record, 24)? != le64(&record, 32)?
        {
            return None;
        }
        let start = le64(&record, 48)?;
        let size = le64(&record, 40)?;
        return (start.checked_add(size)? == offset).then_some((start, size, le64(&record, 32)?));
    }
    let (start, size) = (u64::from(start), u64::from(size));
    (start + size == end).then_some((start, size, u64::from(count)))
}

fn zip64_extra(mut extra: &[u8]) -> Option<&[u8]> {
    while !extra.is_empty() {
        let ident = le16(extra, 0)?;
        let len = usize::from(le16(extra, 2)?);
        if ident == 1 {
            return extra.get(4..4 + len);
        }
        extra = extra.get(4 + len..)?;
    }
    None
}

fn size_value(value: u32, extra: &mut &[u8]) -> Option<u64> {
    if value != u32::MAX {
        return Some(u64::from(value));
    }
    let (value, rest) = extra.split_first_chunk()?;
    *extra = rest;
    Some(u64::from_le_bytes(*value))
}

impl Directory {
    pub(in crate::backend) fn read<R: Read + Seek>(input: &mut Input<R>) -> Option<Self> {
        Self::read_bounded(input, u64::MAX)?.ok()
    }

    pub(crate) fn read_bounded<R: Read + Seek>(
        input: &mut Input<R>,
        max_entries: u64,
    ) -> Option<Result<Self, u64>> {
        let (start, size, count) = end_record(input)?;
        if count > max_entries {
            return Some(Err(count));
        }
        let bytes = input.bytes(start, usize::try_from(size).ok()?, MAX_DIRECTORY)?;
        if count > (bytes.len() / CENTRAL_SIZE) as u64 {
            return None;
        }
        let mut entries = Vec::new();
        let mut rest = bytes.as_slice();
        for _ in 0..count {
            if rest.get(..4) != Some(b"PK\x01\x02") {
                return None;
            }
            let name_end = CENTRAL_SIZE + usize::from(le16(rest, 28)?);
            let extra_end = name_end + usize::from(le16(rest, 30)?);
            let next = extra_end + usize::from(le16(rest, 32)?);
            let name = rest.get(CENTRAL_SIZE..name_end)?;
            let mut extra = zip64_extra(rest.get(name_end..extra_end)?).unwrap_or_default();
            let expanded = size_value(le32(rest, 24)?, &mut extra)?;
            let packed = size_value(le32(rest, 20)?, &mut extra)?;
            let local = size_value(le32(rest, 42)?, &mut extra)?;
            match le16(rest, 34)? {
                0 => {}
                u16::MAX if le32(extra, 0)? == 0 => {}
                _ => return None,
            }
            entries.push(Entry {
                name: name.to_vec(),
                made_by: le16(rest, 4)?,
                flags: le16(rest, 8)?,
                method: le16(rest, 10)?,
                crc: le32(rest, 16)?,
                packed,
                expanded,
                ext_attr: le32(rest, 38)?,
                local,
            });
            rest = rest.get(next..)?;
        }
        rest.is_empty().then_some(Ok(Self { entries, start }))
    }

    pub(in crate::backend) fn get(&self, name: &[u8]) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    pub(in crate::backend) fn open<R: Read + Seek>(
        &self,
        input: &mut Input<R>,
        entry: &Entry,
        cap: usize,
    ) -> Option<Vec<u8>> {
        let expanded = usize::try_from(entry.expanded).ok()?;
        let packed = usize::try_from(entry.packed).ok()?;
        let cap = cap.min(MAX_ART);
        if expanded == 0 || expanded > cap || packed > cap || entry.flags & 0x2041 != 0
            || !matches!(entry.method, 0 | 8) || entry.local.checked_add(LOCAL_SIZE)? > self.start
        {
            return None;
        }
        let local = input.array::<30>(entry.local)?;
        let name_len = usize::from(le16(&local, 26)?);
        let name_at = entry.local + LOCAL_SIZE;
        let data_at = name_at + name_len as u64 + u64::from(le16(&local, 28)?);
        if &local[..4] != b"PK\x03\x04" || le16(&local, 8)? != entry.method
            || le16(&local, 6)? != entry.flags || name_len != entry.name.len()
            || data_at.checked_add(entry.packed)? > self.start
            || input.bytes(name_at, name_len, usize::from(u16::MAX))? != entry.name
        {
            return None;
        }
        let bytes = input.bytes(data_at, packed, cap)?;
        let data = match entry.method {
            0 if packed == expanded => bytes,
            8 => inflate(&bytes, expanded, false).ok()?,
            _ => return None,
        };
        (crc32(&data) == entry.crc).then_some(data)
    }
}
