// The comparator every order here used before its keys were computed once, kept as the oracle.
use super::*;
use crate::backend::dirsize::walked_bytes;
use crate::backend::listing::GioMeta;
use crate::backend::meta::Stat;
use crate::backend::sort::{cmp_extension, directed, is_hidden, name_order};
use crate::backend::testdir::TestDir;
use std::cmp::Ordering;

// "isdir" gives a file the kind folders have, the one way the two can tie.
const GLOBS: &str = concat!(
    "50:image/jpeg:*.jpg\n",
    "50:image/png:*.png\n",
    "50:text/plain:*.txt\n",
    "50:text/x-csrc:*.c:cs\n",
    "50:text/x-c++src:*.C:cs\n",
    "50:application/gzip:*.gz\n",
    "50:text/x-readme:README.txt\n",
    "50:inode/directory:*.isdir\n",
);

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

// Name halves, split at "|": dotfiles, digits, long prefixes, accents, bytes that are not UTF-8, and one extension in several cases.
const STEMS: &[u8] =
    b".|.cfg|IMG_|img_|a|B|0|007|a shared and rather long prefix |caf\xc3\xa9|\xe6\x97\xa5|bad\xff|\xfe|x.y";
const ENDS: &[u8] = b"|.|.txt|.TXT|.Txt|.jpg|.JPG|.png|.c|.C|.tar.gz|.isdir|.7|.07|.\xc3\xa9|.\xff";

fn pick(dice: &mut Dice, halves: &'static [u8]) -> &'static [u8] {
    let halves: Vec<_> = halves.split(|byte| *byte == b'|').collect();
    halves[dice.roll(halves.len())]
}

fn listing(dice: &mut Dice, rows: usize) -> Listing {
    let mut listing = Listing::new();
    let mut seen = std::collections::HashSet::from([b".".to_vec(), b"..".to_vec()]);
    while listing.len() < rows {
        let mut name = pick(dice, STEMS).to_vec();
        if dice.roll(4) > 0 {
            name.extend(dice.roll(rows).to_string().bytes());
        }
        name.extend(pick(dice, ENDS));
        if seen.insert(name.clone()) {
            let kind = dice.roll(8);
            listing.push_entry(&flea::bytename::name_text(&name), kind == 0, kind == 1);
        }
    }
    listing
}

struct Facts<'a> {
    kinds: Vec<&'a str>,
    stats: Vec<Stat>,
    born: Vec<Option<(i64, u32)>>,
    walked: SortSizes,
}

type Options = (bool, bool, bool, bool);

fn oracle(l: &Listing, facts: &Facts, by: &str, options: Options) -> Vec<usize> {
    let (desc, folders, groups, hidden_last) = options;
    let group = |row: usize| match l.is_dir(row) {
        true => 0,
        false if groups && facts.kinds[row].starts_with("image/") => 1,
        false => 2,
    };
    // An extension order never grouped by kind.
    let groups = groups && by != "extension";
    let size = |row: usize| match l.is_dir(row) {
        true => walked_bytes(&facts.walked, row),
        false => facts.stats[row].size,
    };
    let mut order: Vec<usize> = (0..l.len()).collect();
    order.sort_by(|&a, &b| {
        let hidden = is_hidden(l.name(a)).cmp(&is_hidden(l.name(b)));
        if hidden_last && hidden != Ordering::Equal {
            return hidden;
        }
        let part = match (groups, folders) {
            (true, _) => group(a).cmp(&group(b)),
            (false, true) => l.is_dir(b).cmp(&l.is_dir(a)),
            (false, false) => Ordering::Equal,
        };
        if part != Ordering::Equal {
            return part;
        }
        let key = match by {
            "kind" => facts.kinds[a].cmp(facts.kinds[b]),
            "size" => size(a).cmp(&size(b)),
            "mtime" => facts.stats[a].mtime.cmp(&facts.stats[b].mtime),
            "btime" => facts.born[a].cmp(&facts.born[b]),
            _ => Ordering::Equal,
        };
        let by_extension = || {
            if matches!(by, "kind" | "extension") {
                l.is_dir(b).cmp(&l.is_dir(a)).then_with(|| {
                    if l.is_dir(a) {
                        Ordering::Equal
                    } else {
                        cmp_extension(l.name(a), l.name(b))
                    }
                })
            } else {
                Ordering::Equal
            }
        };
        let by_name = || name_order(l.name(a).as_bytes(), l.name(b).as_bytes());
        directed(key.then_with(by_extension).then_with(by_name), desc)
    });
    order
}

fn kinds<'a>(l: &Listing, db: &'a Db) -> Vec<&'a str> {
    let kind = |row| match l.is_dir(row) {
        true => "inode/directory",
        false => db.lookup(l.name(row)).unwrap_or("application/octet-stream"),
    };
    (0..l.len()).map(kind).collect()
}

fn check(source: &Listing, base: &Path, db: &Db, facts: &Facts, keys: &[&str]) {
    for by in keys {
        for bits in 0..16 {
            let options = (bits & 1 > 0, bits & 2 > 0, bits & 4 > 0, bits & 8 > 0);
            let (desc, folders, groups, hidden_last) = options;
            let mut got = source.clone();
            let key = SortKey { by, desc };
            let (_, _, seed) =
                ordered(&mut got, base, db, key, folders, groups, hidden_last).unwrap();
            let want = oracle(source, facts, by, options);
            // Arena offsets tell rows apart even where two names are equal.
            let row = (0..want.len()).find(|&at| got.spans[at].off != source.spans[want[at]].off);
            assert_eq!(
                row, None,
                "{by} (desc, folders, groups, hidden) {options:?}"
            );
            if *by == "size" {
                let bytes = |sizes: &SortSizes, row| walked_bytes(sizes, row);
                assert!(
                    (0..want.len()).all(|at| bytes(&seed, at) == bytes(&facts.walked, want[at]))
                );
            }
        }
    }
}

#[test]
fn every_order_on_disk_is_the_old_comparators_row_for_row() {
    let db = Db::from_str(GLOBS);
    for seed in [0x5eed, 0xf1ea, 0x2026] {
        let dir = TestDir::new("ordering-keyed");
        let base = dir.path();
        let mut dice = Dice(seed);
        let mut source = listing(&mut dice, 400);
        for row in 0..source.len() {
            let path = source.path(base, row);
            if source.is_dir(row) {
                std::fs::create_dir(&path).unwrap();
                std::fs::write(path.join("inside"), vec![0; dice.roll(5) * 100]).unwrap();
            } else if source.spans[row].is_symlink() {
                std::os::unix::fs::symlink("nowhere", &path).unwrap();
            } else {
                std::fs::write(&path, vec![0; dice.roll(5) * 100]).unwrap();
            }
        }
        let (stats, _) = stats_for(base, &mut source);
        let (born, _) = stat_all_btime(base, &source);
        let deadline = Instant::now() + Duration::from_secs(60);
        let walked = sort_walk_known(
            base,
            classify(base),
            &source,
            &stats,
            deadline,
            &Known::new(),
        );
        let kinds = kinds(&source, &db);
        let facts = Facts {
            kinds,
            stats,
            born,
            walked,
        };
        let keys = ["name", "size", "mtime", "btime", "kind", "extension"];
        check(&source, base, &db, &facts, &keys);
    }
}

// A listing gio already filled reads no file, so its base need not exist.
fn check_prefetched(dice: &mut Dice, rows: usize) {
    let db = Db::from_str(GLOBS);
    let mut source = listing(dice, rows);
    for row in 0..source.len() {
        source.gio_meta.push(GioMeta {
            name_off: source.spans[row].off,
            mode: if source.is_dir(row) {
                0o040755
            } else {
                0o100644
            },
            size: dice.roll(9) as u64,
            mtime: dice.roll(9) as i64 - 4,
        });
    }
    let base = Path::new("/nonexistent");
    let (stats, _) = stats_for(base, &mut source);
    let kinds = kinds(&source, &db);
    let facts = Facts {
        kinds,
        stats,
        born: Vec::new(),
        walked: Vec::new(),
    };
    check(
        &source,
        base,
        &db,
        &facts,
        &["name", "mtime", "kind", "extension"],
    );
}

#[test]
fn a_listing_shared_across_cores_keeps_the_old_order() {
    check_prefetched(&mut Dice(0x9e37), 20_000);
}

#[test]
fn short_listings_keep_the_old_order_with_folders_among_files() {
    let mut dice = Dice(0x51ce);
    for rows in 0..400 {
        check_prefetched(&mut dice, rows % 21);
    }
}
