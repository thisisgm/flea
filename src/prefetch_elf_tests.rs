use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn a_binary_has_text_and_writable_segments_and_names_its_libraries() {
    let file = fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let image = Image::read(&file).unwrap();
    let segments = image.segments();
    // Linkers without -z separate-code (e.g. GNU ld on aarch64) merge rodata into Text, so only Text and Writable are universal.
    for kind in [Kind::Text, Kind::Writable] {
        assert!(segments.iter().any(|one| one.kind == kind), "{kind:?}");
    }
    assert!(segments.iter().all(|segment| segment.length > 0));
    let needed = image.needed();
    assert!(needed.iter().any(|name| name == "libc.so.6"), "{needed:?}");
}

#[test]
fn a_synthetic_elf64_classifies_text_read_only_and_writable_segments() {
    let dir = TestDir::new("prefetch-elf-kinds");
    let count = 3usize;
    let mut bytes = vec![0u8; ELF_HEADER_BYTES + count * ELF_PROGRAM_BYTES];
    bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
    bytes[32] = ELF_HEADER_BYTES as u8;
    bytes[54] = ELF_PROGRAM_BYTES as u8;
    bytes[56] = count as u8;
    let flags = [4u32, 4 | PF_X, 4 | PF_W];
    for (index, flag) in flags.into_iter().enumerate() {
        let base = ELF_HEADER_BYTES + index * ELF_PROGRAM_BYTES;
        bytes[base..base + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
        bytes[base + 4..base + 8].copy_from_slice(&flag.to_le_bytes());
        bytes[base + 8..base + 16].copy_from_slice(&((index as u64) * 4096).to_le_bytes());
        bytes[base + 32..base + 40].copy_from_slice(&4096u64.to_le_bytes());
    }
    let path = dir.join("kinds");
    fs::write(&path, &bytes).unwrap();
    let kinds: Vec<Kind> = Image::read(&fs::File::open(path).unwrap())
        .unwrap()
        .segments()
        .into_iter()
        .map(|segment| segment.kind)
        .collect();
    assert_eq!(kinds, vec![Kind::ReadOnly, Kind::Text, Kind::Writable]);
}

#[test]
fn a_file_that_is_not_a_whole_elf64_binary_has_no_image() {
    let dir = TestDir::new("prefetch-elf");
    let mut header = vec![0u8; ELF_HEADER_BYTES];
    header[..6].copy_from_slice(b"\x7fELF\x02\x01");
    // One program header of 56 bytes, placed past the end of the file.
    header[32] = 200;
    header[54] = 56;
    header[56] = 1;
    let cut = dir.join("cut");
    fs::write(&cut, &header).unwrap();
    for path in [
        dir.file("short", "ELF"),
        dir.file("text", &"x".repeat(200)),
        cut,
    ] {
        assert!(Image::read(&fs::File::open(path).unwrap()).is_none());
    }
}

#[test]
fn a_damaged_link_table_names_nothing() {
    let dir = TestDir::new("prefetch-elf-dynamic");
    let mut bytes = vec![0u8; ELF_HEADER_BYTES + ELF_PROGRAM_BYTES + 2 * DYNAMIC_ENTRY_BYTES];
    bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
    bytes[32] = ELF_HEADER_BYTES as u8;
    bytes[54] = ELF_PROGRAM_BYTES as u8;
    bytes[56] = 1;
    // PT_DYNAMIC right after the program table, naming a string table no segment holds.
    bytes[64] = PT_DYNAMIC as u8;
    bytes[72] = (ELF_HEADER_BYTES + ELF_PROGRAM_BYTES) as u8;
    bytes[96] = (2 * DYNAMIC_ENTRY_BYTES) as u8;
    bytes[120] = DT_STRTAB as u8;
    bytes[128..136].fill(0xff);
    bytes[136] = DT_NEEDED as u8;
    let path = dir.join("dynamic");
    fs::write(&path, &bytes).unwrap();
    let file = fs::File::open(path).unwrap();
    assert_eq!(Image::read(&file).unwrap().needed(), Vec::<String>::new());
}
