use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn a_binary_has_text_read_only_and_writable_segments_and_names_its_libraries() {
    let file = fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let image = Image::read(&file).unwrap();
    let segments = image.segments();
    for kind in [Kind::Text, Kind::ReadOnly, Kind::Writable] {
        assert!(segments.iter().any(|one| one.kind == kind), "{kind:?}");
    }
    assert!(segments.iter().all(|segment| segment.length > 0));
    let needed = image.needed();
    assert!(needed.iter().any(|name| name == "libc.so.6"), "{needed:?}");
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
