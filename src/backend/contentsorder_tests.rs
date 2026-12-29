use super::sort_ranked;
use crate::backend::sort::name_order;
use std::cmp::Ordering;

// Reference comparator from before ranking keys were precomputed.
fn ranked(a: &[u8], b: &[u8]) -> Ordering {
    fn depth(path: &[u8]) -> usize {
        path.iter().filter(|&&byte| byte == b'/').count()
    }
    fn name(path: &[u8]) -> &[u8] {
        path.rsplit(|&byte| byte == b'/').next().unwrap_or(path)
    }
    depth(a)
        .cmp(&depth(b))
        .then_with(|| name_order(name(a), name(b)))
        .then_with(|| name_order(a, b))
}

#[test]
fn precomputed_ranking_matches_the_stable_comparator() {
    let paths: &[&[u8]] = &[
        b"z",
        b"",
        b"a/z",
        b"a/",
        b"/a",
        b"/",
        b"//",
        b"a//z",
        b".hidden",
        b"a/.hidden",
        b"README",
        b"readme",
        b"b/a",
        b"a/a",
        b"p10",
        b"p2",
        b"a/\xff",
        b"\xfe",
        b"a/z",
        b"z",
    ];
    for input in [&paths[..0], &paths[..1], paths] {
        let mut items: Vec<_> = input.iter().copied().enumerate().collect();
        let mut reference = items.clone();
        reference.sort_by(|a, b| ranked(a.1, b.1));
        sort_ranked(&mut items, |item| item.1);
        assert_eq!(items, reference);
    }
}
