use super::super::searchbits::mask;
use super::*;

fn prepare(names: &Names, input: &[&[u8]]) -> (Vec<u8>, Vec<PreparedName>) {
    let mut bytes = Vec::new();
    let prepared = input
        .iter()
        .map(|&name| {
            let off = bytes.len() as u32;
            bytes.extend_from_slice(name);
            PreparedName {
                off,
                len: name.len() as u32,
                hash: names.hash.hash_one(name),
                bits: mask(name),
            }
        })
        .collect();
    (bytes, prepared)
}

#[test]
fn search_batch_interns_identical_misses_once() {
    let mut names = Names::new();
    assert_eq!(names.intern(b"seed"), Ok(0));
    let (bytes, prepared) = prepare(&names, &[b"same", b"same"]);
    let mut ids = [EMPTY; 2];
    assert_eq!(
        names.intern_prepared_batch(&bytes, &prepared, &mut ids),
        Ok(())
    );
    assert_eq!(ids, [1, 1]);
    assert_eq!(names.len(), 2);
    assert_eq!(names.get(1), b"same");
}

#[test]
fn search_batch_interns_distinct_misses_on_one_empty_slot() {
    let mut names = Names::new();
    assert_eq!(names.intern(b"seed"), Ok(0));
    let mut candidates = vec![None; names.lookup.len()];
    let (first, second, home) = (0..=names.lookup.len() * 2)
        .find_map(|i| {
            let name = format!("miss{i}");
            let at = names.hash.hash_one(name.as_bytes()) as usize & (names.lookup.len() - 1);
            if names.lookup[at] != EMPTY {
                return None;
            }
            candidates[at].replace(name).map(|first| (first, i, at))
        })
        .expect("more distinct inputs than slots");
    let second = format!("miss{second}");
    let (bytes, prepared) = prepare(&names, &[first.as_bytes(), second.as_bytes()]);
    assert_eq!(names.lookup[home], EMPTY);
    let mut ids = [EMPTY; 2];
    assert_eq!(
        names.intern_prepared_batch(&bytes, &prepared, &mut ids),
        Ok(())
    );
    assert_eq!(ids, [1, 2]);
    assert_eq!(names.lookup[home], 1);
    assert_eq!(names.intern(first.as_bytes()), Ok(1));
    assert_eq!(names.intern(second.as_bytes()), Ok(2));
}

#[test]
fn search_batch_interns_across_a_bitmap_group_boundary() {
    let mut names = Names::new();
    for i in 0..GROUP_NAMES - 1 {
        assert_eq!(names.intern(format!("seed{i}").as_bytes()), Ok(i as u32));
    }
    let (bytes, prepared) = prepare(&names, &[b"za", b"zb", b"zc"]);
    let mut ids = [EMPTY; 3];
    assert_eq!(
        names.intern_prepared_batch(&bytes, &prepared, &mut ids),
        Ok(())
    );
    let boundary = GROUP_NAMES as u32;
    assert_eq!(ids, [boundary - 1, boundary, boundary + 1]);
    let filter = names.filter(mask(b"z"), 0);
    assert_eq!(filter.word_group(0), [0, 0, 0, 1 << 63]);
    assert_eq!(filter.word_group(1), [0b11, 0, 0, 0]);
}

#[test]
fn search_batch_grows_lookup_past_three_quarters_load() {
    let mut names = Names::new();
    for i in 0..11 {
        assert_eq!(names.intern(format!("seed{i}").as_bytes()), Ok(i));
    }
    assert_eq!(names.lookup.len(), 16);
    let (bytes, prepared) = prepare(&names, &[b"first", b"second"]);
    let mut ids = [EMPTY; 2];
    assert_eq!(
        names.intern_prepared_batch(&bytes, &prepared, &mut ids),
        Ok(())
    );
    assert_eq!(names.lookup.len(), 32);
    assert_eq!(ids, [11, 12]);
    assert_eq!(names.intern(b"first"), Ok(11));
    assert_eq!(names.intern(b"second"), Ok(12));
}
