use super::{find_literal, find_short};

// The dependency supplies matching offsets in increasing order.
pub(super) fn candidate_offsets(hay: &[u8], byte: u8) -> impl Iterator<Item = usize> + '_ {
    let upper = byte.to_ascii_uppercase();
    hay.iter()
        .enumerate()
        .filter_map(move |(i, &found)| (found == byte || found == upper).then_some(i))
}

#[kani::proof]
#[kani::unwind(5)]
fn ascii_glob_short_search_takes_first_folded_match() {
    let first_matches: bool = kani::any();
    let mut name = [b'*'; 17];
    name[0] = b'A';
    name[1] = if first_matches { b'B' } else { b'*' };
    name[2] = b'a';
    name[3] = b'b';
    let expected = if first_matches { 0 } else { 2 };
    assert_eq!(find_short(&name, b"ab"), Some(expected));
}

#[kani::proof]
#[kani::unwind(10)]
fn ascii_glob_kmp_retries_overlapping_literal_parts() {
    let byte = kani::any_where(u8::is_ascii);
    let name = [b'*', b'a', b'A', byte, b'A', b'B', b'*'];
    let expected = if byte.eq_ignore_ascii_case(&b'b') {
        Some(1)
    } else if byte.eq_ignore_ascii_case(&b'a') {
        Some(3)
    } else {
        None
    };
    assert_eq!(find_literal(&name, b"aab", &[0, 1, 0]), expected);
}
