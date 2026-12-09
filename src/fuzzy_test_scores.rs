//! Exact scores shared by the backend jump and listing filter tests.

const BOUNDED_STARTS: &str = concat!("axaxaxaxaxaxaxax", "axaxaxaxaxaxaxax", "ab");

pub(crate) const SCORES: &[(&str, &str, i32)] = &[
    ("report.txt", "rep", 34),
    ("raspberry-pie.txt", "rep", 16),
    ("my-notes.txt", "notes", 58),
    ("bignotes.txt", "notes", 52),
    ("SearchStrip.qml", "strip", 58),
    ("searchstrip.qml", "strip", 52),
    ("notes/bench.txt", "bench", 58),
    ("bench/notes.txt", "bench", 38),
    ("axxab", "ab", 16),
    ("axxb", "ab", 12),
    (BOUNDED_STARTS, "ab", 6),
    ("downloads/helper.txt", "dwnhelp", 53),
    ("~/Documents/claude/omarchy", "o", 10),
    ("~/Documents/claude/omarchy", "src", 5),
    ("~/Projects/homelab/nix", "tax", -7),
];
