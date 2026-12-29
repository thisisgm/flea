use crate::backend::{iomount, mime::Db, testdir::TestDir};
use std::sync::Arc;

#[test]
fn list_size_policy_keeps_hidden_partitions_and_legacy_folder_order() {
    let root = TestDir::new("tui-hidden-size");
    let path = root.dir("listing");
    for name in ["A", "Z", ".hidden"] { root.dir(&format!("listing/{name}")); }
    root.file("listing/A/large", &"x".repeat(8192));
    root.file("listing/small.txt", "1234");
    root.file("listing/large.txt", "123456789");
    root.file("listing/.small", "1");
    let list = |policy: bool, hidden_last: bool, desc: bool, hidden: bool| {
        let request = format!(r#"{{"c":"list","by":"size","foldersByName":{policy},"hiddenLast":{hidden_last},"desc":{desc},"foldersFirst":true}}"#);
        let (tx, _rx) = crate::backend::events::channel();
        iomount::list_dir(path.display().to_string(), hidden, 32, request, Arc::new(Db::from_str("")), -1, tx,
            "1 0 8:1 / / rw - ext4 /dev/test rw\n").unwrap()
    };
    for hidden_last in [false, true] {
        for desc in [false, true] {
            let done = list(true, hidden_last, desc, true);
            let names: Vec<_> = (0..done.listing.len()).map(|n| done.listing.name(n)).collect();
            let expected = match (hidden_last, desc) {
                (false, false) => vec![".hidden", "A", "Z", ".small", "small.txt", "large.txt"],
                (false, true) => vec![".hidden", "A", "Z", "large.txt", "small.txt", ".small"],
                (true, false) => vec!["A", "Z", "small.txt", "large.txt", ".hidden", ".small"],
                (true, true) => vec!["A", "Z", "large.txt", "small.txt", ".hidden", ".small"],
            };
            assert_eq!(names, expected, "hiddenLast={hidden_last} desc={desc}");
            assert!(done.sized.is_empty(), "the TUI policy never walks folder sizes");
        }
    }
    for desc in [false, true] {
        let done = list(false, false, desc, false);
        let names: Vec<_> = (0..done.listing.len()).map(|n| done.listing.name(n)).collect();
        assert_eq!(names, if desc { vec!["A", "Z", "large.txt", "small.txt"] }
            else { vec!["Z", "A", "small.txt", "large.txt"] }, "legacy list size order stays unchanged");
    }
}

fn reference_offsets(
    base: &crate::backend::listing::Listing,
    stats: &[crate::backend::meta::Stat],
    desc: bool,
    hidden_last: bool,
) -> Vec<u32> {
    use crate::backend::sort::{directed, is_hidden, name_order};
    use std::cmp::Ordering;
    let mut idx: Vec<usize> = (0..base.len()).collect();
    idx.sort_by(|&a, &b| {
        if hidden_last {
            let h = is_hidden(base.name(a)).cmp(&is_hidden(base.name(b)));
            if h != Ordering::Equal {
                return h;
            }
        }
        match (base.is_dir(a), base.is_dir(b)) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (true, true) => name_order(base.name(a).as_bytes(), base.name(b).as_bytes()),
            (false, false) => directed(
                stats[a]
                    .size
                    .cmp(&stats[b].size)
                    .then_with(|| name_order(base.name(a).as_bytes(), base.name(b).as_bytes())),
                desc,
            ),
        }
    });
    idx.into_iter().map(|i| base.spans[i].off).collect()
}

#[test]
fn keyed_tui_size_order_matches_comparator_across_directions() {
    use super::*;
    // Crosses PARALLEL_ROWS (16_384) so multi-worker merge and tie-run refinement both execute.
    let n = 16_384 + 257;
    let mut base = Listing::with_reserve(n * 24, n);
    let mut stats = Vec::with_capacity(n);
    let mut state = 0x1234_5678_9abc_def0u64;
    for i in 0..n {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let is_dir = state.is_multiple_of(7);
        let hidden = state.is_multiple_of(11);
        let p = if hidden { "." } else { "" };
        let shared = if i % 10 < 3 { "shared_long_prefix_run_" } else { "" };
        let name = if is_dir {
            format!("{p}{shared}Dir_{:06}", state % 50_000)
        } else {
            format!("{p}{shared}file_{:06}.bin", state % 50_000)
        };
        base.push(&name, is_dir);
        stats.push(Stat {
            size: (i as u64 % 37) * 4096,
            mtime: 0,
        });
    }
    for desc in [false, true] {
        for hidden_last in [false, true] {
            let mut got = base.clone();
            sort_with(&mut got, Path::new("/tmp"), desc, hidden_last, PreStat::Stats(&stats));
            let got_offs: Vec<u32> = got.spans.iter().map(|s| s.off).collect();
            assert_eq!(
                got_offs,
                reference_offsets(&base, &stats, desc, hidden_last),
                "desc={desc} hidden_last={hidden_last}"
            );
        }
    }
}

#[test]
fn keyed_tui_size_order_handles_serial_ties_extreme_sizes_and_all_folders() {
    use super::*;
    use crate::backend::sort::sortkeys::KEYED_ROWS;

    // Case 1: un-rekeyable 20-digit serial prefixes + duplicate names + extreme u64 sizes.
    let n = KEYED_ROWS + 256;
    let mut mixed = Listing::with_reserve(n * 48, n);
    let mut stats = Vec::with_capacity(n);
    for i in 0..n {
        let is_dir = i.is_multiple_of(5);
        let hidden = i.is_multiple_of(13);
        let dot = if hidden { "." } else { "" };
        let serial = 9_999_999_999_999_990_000u64 + ((n - i) as u64 / 2);
        let name = if is_dir {
            format!("{dot}12345678901234567890_dir_{serial}")
        } else {
            format!("{dot}12345678901234567890_file_{serial}.bin")
        };
        mixed.push(&name, is_dir);
        let size = match i % 4 {
            0 => 0,
            1 => u64::MAX,
            _ => 4096,
        };
        stats.push(Stat { size, mtime: 0 });
    }
    for desc in [false, true] {
        for hidden_last in [false, true] {
            let mut got = mixed.clone();
            sort_with(&mut got, Path::new("/tmp"), desc, hidden_last, PreStat::Stats(&stats));
            let got_offs: Vec<u32> = got.spans.iter().map(|s| s.off).collect();
            assert_eq!(
                got_offs,
                reference_offsets(&mixed, &stats, desc, hidden_last),
                "mixed desc={desc} hidden_last={hidden_last}"
            );
        }
    }

    // Case 2: all-folders listing (zero files, exercises empty file range).
    let mut dirs = Listing::with_reserve(n * 24, n);
    let zero_stats = vec![Stat { size: 0, mtime: 0 }; n];
    for i in 0..n {
        let dot = if i.is_multiple_of(7) { "." } else { "" };
        dirs.push(&format!("{dot}folder_{:05}", (i * 97) % n), true);
    }
    for desc in [false, true] {
        let mut got = dirs.clone();
        sort_with(&mut got, Path::new("/tmp"), desc, true, PreStat::Stats(&zero_stats));
        let got_offs: Vec<u32> = got.spans.iter().map(|s| s.off).collect();
        assert_eq!(
            got_offs,
            reference_offsets(&dirs, &zero_stats, desc, true),
            "dirs desc={desc}"
        );
    }
}
