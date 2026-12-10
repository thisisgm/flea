use super::*;
use crate::backend::searchblocks::MAX_DIR_ID;
use crate::backend::searchmatch::Matcher;
use crate::backend::searchnames::Names;
use crate::backend::testdir::TestDir;
use std::collections::BTreeSet;

#[test]
fn search_row_is_eight_bytes_and_packs_every_flag_and_boundary_id() {
    assert_eq!(std::mem::size_of::<Row>(), 8);
    let parents = [0u32, 1, 42, MAX_DIR_ID - 1, MAX_DIR_ID, EMPTY];
    let names = [0u32, 1, 1024, u32::MAX - 1];
    for &parent in &parents {
        for &name in &names {
            for is_dir in [false, true] {
                for rule_hidden in [false, true] {
                    let flags = RowFlags::new(is_dir, rule_hidden);
                    let mut row = Row::new(name, parent, flags).expect("in-range row");
                    assert_eq!(row.name, name);
                    assert_eq!(row.parent(), parent);
                    assert_eq!(row.flags().is_dir(), is_dir);
                    assert_eq!(row.flags().rule_hidden(), rule_hidden);
                    let flipped = RowFlags::new(!is_dir, !rule_hidden);
                    row.set_flags(flipped);
                    assert_eq!(row.name, name);
                    assert_eq!(row.parent(), parent);
                    assert_eq!(row.flags().is_dir(), !is_dir);
                    assert_eq!(row.flags().rule_hidden(), !rule_hidden);
                }
            }
        }
    }
    // MAX_DIR_ID + 1 is the internal root sentinel and must never alias EMPTY.
    assert_eq!(
        Row::new(0, MAX_DIR_ID + 1, RowFlags::new(false, false)).err(),
        Some("capacity")
    );
    assert_eq!(
        Row::new(0, 1 << 30, RowFlags::new(true, true)).err(),
        Some("capacity")
    );
    assert_eq!(
        Row::new(0, EMPTY - 1, RowFlags::new(false, true)).err(),
        Some("capacity")
    );
    assert_eq!(
        Row::new(0, 0, RowFlags(RowFlags::MASK + 1)).err(),
        Some("capacity")
    );
}

#[test]
fn search_names_drop_lookup_on_finish_and_lazily_rebuild_with_exact_dedup() {
    let mut dropped = Names::new();
    let mut resident = Names::new();
    let mut initial_ids = Vec::new();
    for i in 0..500u32 {
        let name = format!("item_{i:04}.rs");
        let a = dropped.intern(name.as_bytes()).unwrap();
        let b = resident.intern(name.as_bytes()).unwrap();
        assert_eq!(a, b);
        initial_ids.push((name, a));
    }
    assert!(dropped.lookup_capacity() > 0);
    let bytes_before = dropped.bytes(true);
    dropped.finish();
    assert_eq!(dropped.lookup_capacity(), 0);
    assert!(dropped.bytes(true) < bytes_before);
    for (name, id) in &initial_ids {
        assert_eq!(dropped.get(*id), name.as_bytes());
    }
    // Re-interning existing names lazily rebuilds lookup and preserves every id.
    for (name, id) in &initial_ids {
        assert_eq!(dropped.intern(name.as_bytes()).unwrap(), *id);
        assert_eq!(resident.intern(name.as_bytes()).unwrap(), *id);
    }
    assert!(dropped.lookup_capacity() > 0);
    assert_eq!(dropped.len(), resident.len());
    // Interning new and repeated names after rebuild matches an always-resident table.
    for i in 450..600u32 {
        let name = format!("item_{i:04}.rs");
        assert_eq!(
            dropped.intern(name.as_bytes()).unwrap(),
            resident.intern(name.as_bytes()).unwrap()
        );
    }
    assert_eq!(dropped.len(), resident.len());
    dropped.finish();
    assert_eq!(dropped.lookup_capacity(), 0);
}

#[test]
fn search_index_queries_and_incremental_patch_work_after_lookup_drop() {
    let d = TestDir::new("compact-lazy-rebuild");
    d.dir("alpha");
    d.dir("beta/nested");
    let old = d.file("alpha/render_frame.rs", "");
    d.file("alpha/shared.txt", "");
    d.file("beta/nested/shared.txt", "");
    let mut index = Index::new();
    for i in 0..2100u32 {
        assert!(index.push(format!("pool/{:02}/f_{i:04}.txt", i % 16), false));
    }
    for (path, is_dir) in [
        ("alpha", true),
        ("alpha/render_frame.rs", false),
        ("alpha/shared.txt", false),
        ("beta", true),
        ("beta/nested", true),
        ("beta/nested/shared.txt", false),
    ] {
        assert!(index.push(path, is_dir));
    }
    let bytes_before = index.bytes(true);
    index.finish();
    assert_eq!(index.names.lookup_capacity(), 0);
    assert_eq!(index.blocks.lookup_capacity(), 0);
    assert!(index.bytes(true) < bytes_before + 256 * 1024);

    let search = |index: &Index, query: &str| -> Vec<String> {
        let matcher = Matcher::new(query);
        let mut hits = score_cached(
            &matcher,
            Rows::All(index.len()),
            index,
            &mut QueryScratch::default(),
        );
        hits.sort_by(|a, b| rank_cmp(index, a, b));
        hits.into_iter()
            .map(|(_, row)| index.path(row as usize))
            .collect()
    };
    assert_eq!(search(&index, "render_frame.rs"), ["alpha/render_frame.rs"]);
    assert_eq!(
        search(&index, "beta/nested/shared"),
        ["beta/nested/shared.txt"]
    );
    assert_eq!(index.names.lookup_capacity(), 0);
    assert_eq!(index.blocks.lookup_capacity(), 0);

    // Rename one file and create a duplicate basename after finish().
    let names_before = index.names.len();
    std::fs::rename(&old, d.join("alpha/renamed_frame.rs")).unwrap();
    d.file("alpha/extra_copy.txt", "");
    assert!(index.patch_dir(d.path(), Path::new("alpha"), false, ""));
    assert!(index.names.lookup_capacity() > 0);
    assert_eq!(index.names.len(), names_before + 2);
    assert_eq!(search(&index, "render_frame.rs"), Vec::<String>::new());
    assert_eq!(
        search(&index, "renamed_frame.rs"),
        ["alpha/renamed_frame.rs"]
    );
    assert_eq!(search(&index, "alpha/shared.txt"), ["alpha/shared.txt"]);
}

#[test]
fn search_block_spans_match_exact_row_parents_across_splits_and_swaps() {
    let mut index = Index::new();
    // Interleave directories so extra spans are exercised alongside primary spans.
    for round in 0..4u32 {
        for dir in 0..5u32 {
            for item in 0..6u32 {
                assert!(index.push(format!("d{dir}/r{round}_f{item}.txt"), false));
            }
        }
        assert!(index.push(format!("top_{round}.txt"), false));
    }
    let check_invariants = |index: &Index| {
        let mut seen = BTreeSet::new();
        for dir in std::iter::once(EMPTY).chain(0..index.blocks.len() as u32) {
            let expected: BTreeSet<u32> = (0..index.rows.len() as u32)
                .filter(|&row| index.rows[row as usize].parent() == dir)
                .collect();
            let actual_vec: Vec<u32> = index.blocks.dir_rows(dir).collect();
            let actual: BTreeSet<u32> = actual_vec.iter().copied().collect();
            assert_eq!(actual.len(), actual_vec.len(), "duplicate row in dir {dir}");
            assert_eq!(actual, expected, "span mismatch for dir {dir}");
            assert_eq!(
                index.blocks.first_row(dir).is_some(),
                !expected.is_empty(),
                "first_row emptiness mismatch for dir {dir}"
            );
            for row in actual {
                assert!(seen.insert(row), "row {row} owned by multiple dirs");
            }
        }
        assert_eq!(seen.len(), index.rows.len());
    };
    check_invariants(&index);

    // Delete middle, start, end, same-parent tail, and cross-parent rows.
    for step in 0..60 {
        let len = index.rows.len();
        let target = match step % 5 {
            0 => len / 2,
            1 => 0,
            2 => len - 1,
            3 => (len / 3).min(len - 1),
            _ => (len * 2 / 3).min(len - 1),
        };
        index.remove_row(target);
        check_invariants(&index);
    }
    // Drop a whole directory block and push new rows into surviving directories.
    let d2_name = index.names.intern(b"d2").unwrap();
    let drop_dir = index
        .blocks
        .directory(&index.names, EMPTY, d2_name)
        .unwrap();
    index.drop_block(drop_dir);
    check_invariants(&index);
    assert!(index.push("d0/added_after_deletes.txt", false));
    assert!(index.push("top_after_deletes.txt", true));
    check_invariants(&index);
}
