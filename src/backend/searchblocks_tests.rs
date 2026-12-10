use super::{display_len, Blocks, Names, EMPTY};
use std::hash::BuildHasher;

#[test]
fn search_blocks_probe_distance_stays_short_on_sequential_ids() {
    let mut names = Names::new();
    let mut blocks = Blocks::new();
    let mut parents = vec![EMPTY];
    for i in 0..30_000u32 {
        let name = names.intern(format!("d{}", i % 97).as_bytes()).unwrap();
        let parent = parents[i as usize / 8];
        parents.push(blocks.directory(&names, parent, name).unwrap());
    }
    let mask = blocks.lookup.len() - 1;
    let mut total = 0;
    for (at, &id) in blocks.lookup.iter().enumerate() {
        if id == EMPTY {
            continue;
        }
        let dir = &blocks.dirs[id as usize];
        let home = blocks.hash.hash_one((dir.parent, dir.name)) as usize & mask;
        total += (at + blocks.lookup.len() - home) & mask;
    }
    let mean = total as f64 / blocks.len() as f64;
    assert!(
        mean < 2.0,
        "mean probe distance {mean} on sequential directory ids: the low hash bits are weak"
    );
}

#[test]
fn search_display_length_matches_lossy_utf8_for_every_two_byte_input() {
    for first in 0..=u8::MAX {
        for second in 0..=u8::MAX {
            let bytes = [first, second];
            assert_eq!(display_len(&bytes), String::from_utf8_lossy(&bytes).len());
        }
    }
}

#[test]
fn search_display_length_handles_valid_runs_and_truncated_invalid_sequences() {
    let cases: &[&[u8]] = &[
        b"",
        b"plain",
        "caf\u{e9}/\u{20000}".as_bytes(),
        b"a\xffb\xfec",
        b"\xe2\x82",
        b"a\xf0\x9f\x92",
        b"\xed\xa0\x80",
        b"\xf4\x90\x80\x80",
        b"\xe2\x82\xac\xe2\x82\xff\xf0\xa0\x80\x80\xf0\x9f",
    ];
    for bytes in cases {
        for end in 0..=bytes.len() {
            assert_eq!(
                display_len(&bytes[..end]),
                String::from_utf8_lossy(&bytes[..end]).len()
            );
        }
    }
}
