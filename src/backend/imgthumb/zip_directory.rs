use super::container::{Input, MAX_ART};
use flea::inflate::{crc32, inflate};
use std::io::{Read, Seek};

const END_SIZE: usize = 22;
const CENTRAL_SIZE: usize = 46;
const LOCAL_SIZE: u64 = 30;
const MAX_DIRECTORY: usize = 4 * 1024 * 1024;
// Largest legal single central-directory record is 46 + 3 * 65535 = 196651 bytes.
const STREAM_CHUNK: usize = 256 * 1024;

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

pub(in crate::backend) struct RawEntry<'a> {
    pub name: &'a [u8],
    pub extra: &'a [u8],
    pub made_by: u16,
    pub flags: u16,
    pub packed: u64,
    pub expanded: u64,
    pub ext_attr: u32,
    pub local: u64,
}

pub(in crate::backend) enum VisitStatus {
    Done,
    Fallback,
    Aborted,
}

struct EndRecord {
    start: u64,
    size: u64,
    count: u64,
    tail_start: u64,
    tail: Vec<u8>,
}

impl EndRecord {
    fn tail_slice(&self) -> Option<&[u8]> {
        let rel = usize::try_from(self.start.checked_sub(self.tail_start)?).ok()?;
        let size = usize::try_from(self.size).ok()?;
        self.tail.get(rel..rel.checked_add(size)?)
    }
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

fn tail_array<const N: usize, R: Read + Seek>(
    input: &mut Input<R>,
    tail_start: u64,
    tail: &[u8],
    offset: u64,
) -> Option<[u8; N]> {
    if let Some(rel) = offset.checked_sub(tail_start).and_then(|v| usize::try_from(v).ok())
        && let Some(slice) = rel.checked_add(N).and_then(|end| tail.get(rel..end))
        && let Ok(arr) = slice.try_into()
    {
        return Some(arr);
    }
    input.array::<N>(offset)
}

fn end_record<R: Read + Seek>(input: &mut Input<R>) -> Option<EndRecord> {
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
    let locator = end
        .checked_sub(20)
        .and_then(|at| tail_array::<20, _>(input, tail_start, &tail, at));
    if let Some(locator) = locator.filter(|data| &data[..4] == b"PK\x06\x07") {
        let offset = le64(&locator, 8)?;
        let record = tail_array::<56, _>(input, tail_start, &tail, offset)?;
        let directory_end = end.checked_sub(20)?;
        let body_len = le64(&record, 4)?;
        if le32(&locator, 4)? != 0
            || le32(&locator, 16)? != 1
            || &record[..4] != b"PK\x06\x06"
            || body_len < 44
            || offset.checked_add(12)?.checked_add(body_len)? != directory_end
            || le64(&record, 16)? != 0
            || le64(&record, 24)? != le64(&record, 32)?
        {
            return None;
        }
        let (start, size, count) = (le64(&record, 48)?, le64(&record, 40)?, le64(&record, 32)?);
        return (start.checked_add(size)? == offset)
            .then_some(EndRecord { start, size, count, tail_start, tail });
    }
    if count == u16::MAX || size == u32::MAX || start == u32::MAX {
        return None;
    }
    let (start, size) = (u64::from(start), u64::from(size));
    (start + size == end).then_some(EndRecord {
        start,
        size,
        count: u64::from(count),
        tail_start,
        tail,
    })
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

fn central_record_len(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < CENTRAL_SIZE {
        return None;
    }
    let name_end = CENTRAL_SIZE + usize::from(le16(bytes, 28)?);
    let extra_end = name_end + usize::from(le16(bytes, 30)?);
    Some(extra_end + usize::from(le16(bytes, 32)?))
}

fn parse_raw_entry(bytes: &[u8]) -> Option<(RawEntry<'_>, usize)> {
    if bytes.get(..4) != Some(b"PK\x01\x02") {
        return None;
    }
    let name_end = CENTRAL_SIZE + usize::from(le16(bytes, 28)?);
    let extra_end = name_end + usize::from(le16(bytes, 30)?);
    let next = extra_end + usize::from(le16(bytes, 32)?);
    let name = bytes.get(CENTRAL_SIZE..name_end)?;
    let extra_bytes = bytes.get(name_end..extra_end)?;
    if bytes.len() < next {
        return None;
    }
    let mut extra = zip64_extra(extra_bytes).unwrap_or_default();
    let expanded = size_value(le32(bytes, 24)?, &mut extra)?;
    let packed = size_value(le32(bytes, 20)?, &mut extra)?;
    let local = size_value(le32(bytes, 42)?, &mut extra)?;
    match le16(bytes, 34)? {
        0 => {}
        u16::MAX if le32(extra, 0)? == 0 => {}
        _ => return None,
    }
    Some((
        RawEntry {
            name,
            extra: extra_bytes,
            made_by: le16(bytes, 4)?,
            flags: le16(bytes, 8)?,
            packed,
            expanded,
            ext_attr: le32(bytes, 38)?,
            local,
        },
        next,
    ))
}

// Stream every central-directory record in O(1) memory, calling on_progress after each read.
pub(in crate::backend) fn visit_central_directory<R: Read + Seek>(
    input: &mut Input<R>,
    max_directory: u64,
    on_progress: &mut dyn FnMut() -> bool,
    on_entry: &mut dyn FnMut(RawEntry<'_>, u64) -> bool,
) -> VisitStatus {
    let Some(end) = end_record(input) else {
        return VisitStatus::Fallback;
    };
    if !on_progress() {
        return VisitStatus::Aborted;
    }
    if end.size > max_directory || end.count > end.size / CENTRAL_SIZE as u64 {
        return VisitStatus::Fallback;
    }
    if end.count == 0 {
        return if end.start == 0 && end.size == 0 {
            VisitStatus::Done
        } else {
            VisitStatus::Fallback
        };
    }
    if let Some(mut rest) = end.tail_slice() {
        for _ in 0..end.count {
            let Some((entry, next)) = parse_raw_entry(rest) else {
                return VisitStatus::Fallback;
            };
            if !on_entry(entry, end.start) {
                return VisitStatus::Fallback;
            }
            rest = &rest[next..];
        }
        return if rest.is_empty() { VisitStatus::Done } else { VisitStatus::Fallback };
    }
    if input.seek_start(end.start).is_none() {
        return VisitStatus::Fallback;
    }
    let mut buf = vec![0u8; STREAM_CHUNK];
    let (mut valid, mut remaining, mut seen) = (0usize, end.size, 0u64);
    loop {
        let mut pos = 0usize;
        while seen < end.count {
            let Some(need) = central_record_len(&buf[pos..valid]) else {
                break;
            };
            if need > valid - pos {
                break;
            }
            let Some((entry, next)) = parse_raw_entry(&buf[pos..valid]) else {
                return VisitStatus::Fallback;
            };
            if !on_entry(entry, end.start) {
                return VisitStatus::Fallback;
            }
            pos += next;
            seen += 1;
        }
        if pos > 0 {
            buf.copy_within(pos..valid, 0);
            valid -= pos;
        }
        if remaining == 0 {
            return if seen == end.count && valid == 0 {
                VisitStatus::Done
            } else {
                VisitStatus::Fallback
            };
        }
        if valid == buf.len() {
            return VisitStatus::Fallback;
        }
        let want = (buf.len() - valid).min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let Some(got) = input.read_chunk(&mut buf[valid..valid + want]) else {
            return VisitStatus::Fallback;
        };
        if !on_progress() {
            return VisitStatus::Aborted;
        }
        if got == 0 {
            return VisitStatus::Fallback;
        }
        valid += got;
        remaining -= got as u64;
    }
}

impl Directory {
    pub(in crate::backend) fn read<R: Read + Seek>(input: &mut Input<R>) -> Option<Self> {
        Self::read_bounded(input, u64::MAX)?.ok()
    }

    pub(crate) fn read_bounded<R: Read + Seek>(
        input: &mut Input<R>,
        max_entries: u64,
    ) -> Option<Result<Self, u64>> {
        let end = end_record(input)?;
        if end.count > max_entries {
            return Some(Err(end.count));
        }
        let size = usize::try_from(end.size).ok()?;
        if size > MAX_DIRECTORY {
            return None;
        }
        let owned;
        let bytes = if let Some(slice) = end.tail_slice() {
            slice
        } else {
            owned = input.bytes(end.start, size, MAX_DIRECTORY)?;
            owned.as_slice()
        };
        if end.count > (bytes.len() / CENTRAL_SIZE) as u64 {
            return None;
        }
        let mut entries = Vec::new();
        let mut rest = bytes;
        for _ in 0..end.count {
            let (raw, next) = parse_raw_entry(rest)?;
            entries.push(Entry {
                name: raw.name.to_vec(),
                made_by: raw.made_by,
                flags: raw.flags,
                method: le16(rest, 10)?,
                crc: le32(rest, 16)?,
                packed: raw.packed,
                expanded: raw.expanded,
                ext_attr: raw.ext_attr,
                local: raw.local,
            });
            rest = &rest[next..];
        }
        rest.is_empty().then_some(Ok(Self { entries, start: end.start }))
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
        if expanded == 0
            || expanded > cap
            || packed > cap
            || entry.flags & 0x2041 != 0
            || !matches!(entry.method, 0 | 8)
            || entry.local.checked_add(LOCAL_SIZE)? > self.start
        {
            return None;
        }
        let local = input.array::<30>(entry.local)?;
        let name_len = usize::from(le16(&local, 26)?);
        let name_at = entry.local + LOCAL_SIZE;
        let data_at = name_at.checked_add(name_len as u64)?.checked_add(u64::from(le16(&local, 28)?))?;
        if &local[..4] != b"PK\x03\x04"
            || le16(&local, 8)? != entry.method
            || le16(&local, 6)? != entry.flags
            || name_len != entry.name.len()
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
