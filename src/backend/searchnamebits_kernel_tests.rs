use super::*;
use super::super::super::searchbits::{mask, possible_unknown};

#[test]
fn name_bitmap_kernels_match_scalar_at_every_tail_size() {
    let mut bits = NameBits::new();
    let candidates: Vec<_> = (0..600)
        .map(|i| {
            let words: [&[u8]; 10] = [
                b"abcdefgh.rs", b"abcd_fgh.rs", b"ab__efgh.rs", b"abcde.txt", b"abcde",
                b"xyz.bin", b"_fgh.rs", b"ab___fgh.rs", b"\xff.rs", b"",
            ];
            mask(words[(i * 7 + i / 64) % words.len()])
        })
        .collect();
    let queries = [
        (0, Unknown::default()),
        (mask(b"abcdefgh.rs"), Unknown::default()),
        (mask(b"abc"), Unknown::default()),
        (mask(b"./"), Unknown::default()),
        (mask(b"a\xff"), Unknown { literal: 1, editable: 0 }),
        (mask(b"ab\xff"), Unknown { literal: 0, editable: 1 }),
        (mask(b"ab\xff"), Unknown { literal: 0, editable: 2 }),
    ];
    for len in 0..=candidates.len() {
        if let Some(&candidate) = len.checked_sub(1).and_then(|i| candidates.get(i)) {
            bits.insert(len - 1, candidate);
        }
        for budget in 0..=2 {
            for (query, unknown) in queries {
                let filter = bits.filter_unknown(query, budget, unknown);
                for (group, entries) in candidates[..len].chunks(GROUP_NAMES).enumerate() {
                    let actual: Vec<_> = filter.names(group, entries.len()).collect();
                    let expected: Vec<_> = entries.iter().enumerate()
                        .filter(|&(_, &bits)| possible_unknown(query, bits, budget, unknown))
                        .map(|(i, _)| i)
                        .collect();
                    assert_eq!(actual, expected, "len {len}, group {group}, budget {budget}");
                    if !filter.reject_known {
                        let (required, editable) = filter.classes[..filter.count].split_at(filter.mandatory);
                        let columns = &bits.groups[group];
                        let reference = kernel::scalar(columns, required, editable, filter.budget);
                        assert_eq!(filter.word_group(group), reference);
                        #[cfg(target_arch = "x86_64")]
                        // SAFETY: SSE2 is baseline on x86_64.
                        unsafe {
                            assert_eq!(kernel::sse2(columns, required, editable, filter.budget), reference);
                        }
                    }
                }
            }
        }
    }
}
