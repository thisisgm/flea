// The parts of an ELF64 file a launch reads before it runs: its segments, and the libraries it is linked with.
use std::fs;
use std::os::unix::fs::FileExt;

const ELF_HEADER_BYTES: usize = 64;
const ELF_PROGRAM_BYTES: usize = 56;
const MAX_PROGRAMS: usize = 64;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
// PF_R, PF_W and PF_X: a segment with none of them is never touched.
const PF_ANY: u32 = 7;
const DYNAMIC_ENTRY_BYTES: usize = 16;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const MAX_DYNAMIC_BYTES: u64 = 64 * 1024;
const MAX_NEEDED: usize = 128;
const MAX_NAME_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Writable,
    Text,
    ReadOnly,
}

#[derive(Debug, PartialEq)]
pub(super) struct Segment {
    pub(super) offset: u64,
    pub(super) length: u64,
    pub(super) kind: Kind,
    address: u64,
}

/// One file's program table, read once.
pub(super) struct Image<'a> {
    file: &'a fs::File,
    table: Vec<u8>,
    size: usize,
}

impl<'a> Image<'a> {
    /// None for anything but a little-endian ELF64 file.
    pub(super) fn read(file: &'a fs::File) -> Option<Self> {
        let mut header = [0u8; ELF_HEADER_BYTES];
        file.read_exact_at(&mut header, 0).ok()?;
        if !header.starts_with(b"\x7fELF\x02\x01") {
            return None;
        }
        let size = usize::from(u16::from_le_bytes([header[54], header[55]]));
        let count = usize::from(u16::from_le_bytes([header[56], header[57]]));
        if size < ELF_PROGRAM_BYTES || count > MAX_PROGRAMS {
            return None;
        }
        let mut table = vec![0u8; size * count];
        file.read_exact_at(&mut table, long(&header, 32)).ok()?;
        Some(Self { file, table, size })
    }

    fn programs(&self) -> impl Iterator<Item = &[u8]> {
        self.table.chunks_exact(self.size)
    }

    /// Every PT_LOAD segment: read-only data and relocations, text, and writable data.
    pub(super) fn segments(&self) -> Vec<Segment> {
        self.programs()
            .filter_map(|entry| {
                let flags = word(entry, 4);
                let kind = match (flags & PF_W != 0, flags & PF_X != 0) {
                    (true, _) => Kind::Writable,
                    (false, true) => Kind::Text,
                    (false, false) => Kind::ReadOnly,
                };
                let segment = Segment {
                    offset: long(entry, 8),
                    length: long(entry, 32),
                    kind,
                    address: long(entry, 16),
                };
                (word(entry, 0) == PT_LOAD && flags & PF_ANY != 0 && segment.length > 0)
                    .then_some(segment)
            })
            .collect()
    }

    /// The DT_NEEDED names, in link order. Sample output: ["libxcb.so.1", "libfontconfig.so.1", "libc.so.6"].
    pub(super) fn needed(&self) -> Vec<String> {
        let Some(dynamic) = self.dynamic() else {
            return Vec::new();
        };
        let entries = || {
            dynamic
                .as_chunks::<DYNAMIC_ENTRY_BYTES>()
                .0
                .iter()
                .map(|entry| (long(entry, 0), long(entry, 8)))
        };
        let strings = entries()
            .find(|(tag, _)| *tag == DT_STRTAB)
            .and_then(|(_, address)| self.offset_of(address));
        let Some(strings) = strings else {
            return Vec::new();
        };
        entries()
            .filter(|(tag, _)| *tag == DT_NEEDED)
            .take(MAX_NEEDED)
            .filter_map(|(_, at)| self.name(strings.checked_add(at)?))
            .collect()
    }

    fn dynamic(&self) -> Option<Vec<u8>> {
        let entry = self.programs().find(|entry| word(entry, 0) == PT_DYNAMIC)?;
        let mut bytes = vec![0u8; long(entry, 32).min(MAX_DYNAMIC_BYTES) as usize];
        self.file.read_exact_at(&mut bytes, long(entry, 8)).ok()?;
        Some(bytes)
    }

    fn offset_of(&self, address: u64) -> Option<u64> {
        self.segments().iter().find_map(|segment| {
            let into = address.checked_sub(segment.address)?;
            (into < segment.length)
                .then(|| segment.offset.checked_add(into))
                .flatten()
        })
    }

    fn name(&self, at: u64) -> Option<String> {
        let mut bytes = [0u8; MAX_NAME_BYTES];
        let read = self.file.read_at(&mut bytes, at).ok()?;
        let end = bytes[..read].iter().position(|byte| *byte == 0)?;
        String::from_utf8(bytes[..end].to_vec())
            .ok()
            .filter(|name| !name.is_empty() && !name.contains('/'))
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|i| bytes[at + i]))
}

fn long(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(std::array::from_fn(|i| bytes[at + i]))
}

#[cfg(test)]
#[path = "prefetch_elf_tests.rs"]
mod tests;
