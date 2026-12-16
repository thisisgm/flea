//! The libraries an ELF executable names in its dynamic section, read with no tool beside the test.
use std::path::Path;

// ELF64 program header types and dynamic tags, from elf.h.
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
// ELF64 header and program header field offsets, and the size of one dynamic entry.
const E_PHOFF: usize = 0x20;
const E_PHENTSIZE: usize = 0x36;
const E_PHNUM: usize = 0x38;
const P_OFFSET: usize = 8;
const P_VADDR: usize = 16;
const P_FILESZ: usize = 32;
const DYN_BYTES: usize = 16;
const D_VAL: usize = 8;

/// Every DT_NEEDED name of a little-endian ELF64 executable.
pub fn needed(path: &Path) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    assert!(
        bytes.starts_with(b"\x7fELF") && bytes[4] == 2 && bytes[5] == 1,
        "{} is not a little-endian ELF64 file",
        path.display()
    );
    let half = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    let (offset, size, count) = (long(E_PHOFF) as usize, half(E_PHENTSIZE), half(E_PHNUM));
    let mut loads = Vec::new();
    let mut dynamic = None;
    for header in (0..count).map(|index| offset + index * size) {
        let (kind, file_at, address, length) = (
            word(header),
            long(header + P_OFFSET),
            long(header + P_VADDR),
            long(header + P_FILESZ),
        );
        match kind {
            PT_LOAD => loads.push((address, file_at, length)),
            PT_DYNAMIC => dynamic = Some((file_at as usize, length as usize)),
            _ => {}
        }
    }
    let (start, length) = dynamic.expect("a dynamically linked executable");
    let mut names = Vec::new();
    let mut table = None;
    for entry in (start..start + length).step_by(DYN_BYTES) {
        match (long(entry), long(entry + D_VAL)) {
            (DT_NULL, _) => break,
            (DT_NEEDED, at) => names.push(at as usize),
            (DT_STRTAB, address) => table = Some(address),
            _ => {}
        }
    }
    let address = table.expect("a string table");
    let (base, file_at, _) = loads
        .into_iter()
        .find(|&(base, _, length)| (base..base + length).contains(&address))
        .expect("a string table inside a loaded segment");
    let strings = (file_at + address - base) as usize;
    names
        .into_iter()
        .map(|at| {
            let from = strings + at;
            let end = bytes[from..].iter().position(|b| *b == 0).unwrap();
            String::from_utf8_lossy(&bytes[from..from + end]).into_owned()
        })
        .collect()
}
