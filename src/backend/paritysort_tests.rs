use super::*;
use flea::bytename::name_text;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.next() as usize) % items.len()]
    }

    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next() as usize) % (hi - lo + 1)
    }
}

fn push_random_entry(l: &mut Listing, rng: &mut Rng, id: usize) {
    let stems: &[&[u8]] = &[
        b"a",
        b"b",
        b"m",
        b"x",
        b"z",
        b"README",
        b"file_2",
        b"file_10",
        b"file_01",
        b"Apple",
        b"apple",
        b"bad\xff",
        b"nonutf\xfe\x80",
        b"\x81\x82",
    ];
    let exts: &[&[u8]] = &[
        b"", b".", b".txt", b".TXT", b".rs", b".md", b".png", b".tar.gz", b".a", b".z", b".\xff",
        b".c\xfe",
    ];
    let mut raw = Vec::new();
    if rng.next().is_multiple_of(4) {
        raw.push(b'.');
    }
    raw.extend_from_slice(rng.pick(stems));
    if rng.next().is_multiple_of(2) {
        raw.extend_from_slice(format!("{id}").as_bytes());
    }
    raw.extend_from_slice(rng.pick(exts));
    let is_dir = rng.next().is_multiple_of(3);
    let text = name_text(&raw);
    l.push(&text, is_dir);
}

fn mixed_listing(seed: u64, count: usize) -> Listing {
    let mut rng = Rng(seed);
    let mut l = Listing::new();
    // Seed every required shape directly so small lists always include them.
    for (raw, dir) in [
        (&b".bashrc"[..], false),
        (&b".hidden.txt"[..], false),
        (&b".cache"[..], true),
        (&b"README"[..], false),
        (&b"trailing."[..], false),
        (&b"folder"[..], true),
        (&b"dir.rs"[..], true),
        (&b"a.zzz"[..], false),
        (&b"c.aaa"[..], false),
        (&b"bad\xff.txt"[..], false),
        (&b"bad\xfe"[..], false),
        (&b".\xff"[..], false),
        (&b"dir\x80.md"[..], true),
        (&b"x.\xff"[..], false),
    ] {
        if l.len() < count {
            l.push(&name_text(raw), dir);
        }
    }
    while l.len() < count {
        let id = l.len();
        push_random_entry(&mut l, &mut rng, id);
    }
    l
}

fn names(l: &Listing) -> Vec<&str> {
    (0..l.len()).map(|i| l.name(i)).collect()
}

#[test]
fn extension_and_random_need_only_names_and_preserve_the_snapshot() {
    let mut l = Listing::new();
    for name in ["c.txt", "b.rs", "a.txt", "README"] {
        l.push(name, false);
    }
    sort(&mut l, "extension", false, true, false);
    assert_eq!(
        (l.name(0), l.name(1), l.name(2), l.name(3)),
        ("README", "b.rs", "a.txt", "c.txt")
    );
    sort(&mut l, "random", false, true, false);
    let mut sorted = names(&l);
    sorted.sort();
    assert_eq!(sorted, ["README", "a.txt", "b.rs", "c.txt"]);
}

#[test]
fn extension_compare_is_a_total_order_for_every_pair_and_triple() {
    for seed in 1..=8u64 {
        let l = mixed_listing(seed * 97 + 1, 28);
        for desc in [false, true] {
            for folders in [false, true] {
                for hidden_last in [false, true] {
                    let cmp = |a, b| {
                        compare_row(&l, "extension", &[], (desc, folders, hidden_last), a, b)
                    };
                    for i in 0..l.len() {
                        assert_eq!(cmp(i, i), Ordering::Equal);
                        for j in 0..l.len() {
                            let ij = cmp(i, j);
                            assert_eq!(ij, cmp(j, i).reverse(), "antisymmetry {i} {j}");
                            for k in 0..l.len() {
                                let jk = cmp(j, k);
                                let ik = cmp(i, k);
                                if ij == Ordering::Less && jk != Ordering::Greater {
                                    assert_eq!(
                                        ik,
                                        Ordering::Less,
                                        "transitivity failed: ({desc},{folders},{hidden_last}) {:?} < {:?} <= {:?}",
                                        (l.name(i), l.is_dir(i)),
                                        (l.name(j), l.is_dir(j)),
                                        (l.name(k), l.is_dir(k)),
                                    );
                                }
                                if ij == Ordering::Equal && jk == Ordering::Equal {
                                    assert_eq!(
                                        ik,
                                        Ordering::Equal,
                                        "equivalence failed {i} {j} {k}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn extension_sort_handles_1000_random_mixed_lists_without_panic() {
    let mut rng = Rng(0x5eed_2424_u64);
    for case in 0..1000usize {
        let count = rng.range(21, 200);
        let desc = (case & 1) != 0;
        let hidden_last = (case & 2) != 0;
        let mut l = mixed_listing(case as u64 * 131 + 7, count);
        sort(&mut l, "extension", desc, false, hidden_last);
        for i in 1..l.len() {
            assert_ne!(
                compare_row(&l, "extension", &[], (desc, false, hidden_last), i - 1, i),
                Ordering::Greater,
                "out of order at case {case} row {i}"
            );
        }
    }
}

#[test]
fn extension_sort_orders_folders_before_files_and_reverses_under_desc() {
    let build = || {
        let mut l = Listing::new();
        for (name, dir) in [
            ("b.txt", false),
            ("z_dir", true),
            ("a.rs", false),
            ("a_dir.txt", true),
            ("README", false),
            (".dot_dir", true),
            (".dot.aa", false),
        ] {
            l.push(name, dir);
        }
        l
    };

    // foldersFirst=false, desc=false: folders by name, then files by extension then name.
    let mut asc = build();
    sort(&mut asc, "extension", false, false, false);
    assert_eq!(
        names(&asc),
        [
            ".dot_dir",
            "a_dir.txt",
            "z_dir",
            "README",
            ".dot.aa",
            "a.rs",
            "b.txt",
        ]
    );

    // foldersFirst=false, desc=true: exact reverse of ascending, so folders come last.
    let mut desc = build();
    sort(&mut desc, "extension", true, false, false);
    assert_eq!(
        names(&desc),
        [
            "b.txt",
            "a.rs",
            ".dot.aa",
            "README",
            "z_dir",
            "a_dir.txt",
            ".dot_dir",
        ]
    );

    // foldersFirst=true, desc=true: folders stay first; each side reverses.
    let mut ff_desc = build();
    sort(&mut ff_desc, "extension", true, true, false);
    assert_eq!(
        names(&ff_desc),
        [
            "z_dir",
            "a_dir.txt",
            ".dot_dir",
            "b.txt",
            "a.rs",
            ".dot.aa",
            "README",
        ]
    );

    // hiddenLast=true, foldersFirst=false: visible block then hidden block; desc reverses inside each.
    let mut hl_asc = build();
    sort(&mut hl_asc, "extension", false, false, true);
    assert_eq!(
        names(&hl_asc),
        [
            "a_dir.txt",
            "z_dir",
            "README",
            "a.rs",
            "b.txt",
            ".dot_dir",
            ".dot.aa",
        ]
    );
    let mut hl_desc = build();
    sort(&mut hl_desc, "extension", true, false, true);
    assert_eq!(
        names(&hl_desc),
        [
            "b.txt",
            "a.rs",
            "README",
            "z_dir",
            "a_dir.txt",
            ".dot.aa",
            ".dot_dir",
        ]
    );

    // Folders-only and files-only listings keep the same order regardless of foldersFirst.
    let mut dirs = Listing::new();
    for name in ["z.a", "a.z", "m"] {
        dirs.push(name, true);
    }
    sort(&mut dirs, "extension", false, false, false);
    assert_eq!(names(&dirs), ["a.z", "m", "z.a"]);

    let mut files = Listing::new();
    for name in ["c.txt", "b.rs", "README"] {
        files.push(name, false);
    }
    sort(&mut files, "extension", false, false, false);
    assert_eq!(names(&files), ["README", "b.rs", "c.txt"]);
}
