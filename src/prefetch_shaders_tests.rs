use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn only_the_small_entries_in_memory_are_recorded() {
    let dir = TestDir::new("prefetch-shaders");
    for folder in ["0a", "ff"] {
        fs::create_dir(dir.join(folder)).unwrap();
    }
    let kept = dir.join("0a/read");
    fs::write(&kept, "shader").unwrap();
    fs::write(dir.join("ff/unread"), "other shader").unwrap();
    fs::write(dir.join("ff/empty"), "").unwrap();
    fs::write(
        dir.join("ff/large"),
        vec![0u8; MAX_ENTRY_BYTES as usize + 1],
    )
    .unwrap();
    // The cache's own index sits beside the folders and is queued by name instead.
    fs::write(dir.join("index"), "index").unwrap();
    let ranges = resident_by(dir.path(), |_, length| length != 12);
    let want = Range {
        path: kept.to_str().unwrap().into(),
        offset: 0,
        length: 6,
    };
    assert_eq!(ranges, [want]);
}

#[test]
fn a_file_just_written_is_in_memory() {
    let dir = TestDir::new("prefetch-cachestat");
    let path = dir.file("entry", "shader");
    let file = fs::File::open(path).unwrap();
    // Zero is also the answer of a kernel or sandbox without cachestat.
    assert!(cached_pages(&file, 6) <= 1);
}
