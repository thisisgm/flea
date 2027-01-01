// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// 5,000 flat file moves must complete in linear O(M) time with zero symlink-index rescans, with 0 or 1 unrelated symlink.
#[test]
fn r5_flat_5000_moves_scale_linearly_with_zero_and_one_symlink() {
    const MOVES: usize = 5000;
    let id = |ino: u64| {
        ItemIdentity::from_parts(
            7,
            ino,
            0o100000,
            16,
            (1_700_000_000, 0),
            (1_700_000_000, 0),
            None,
        )
    };
    for with_link in [false, true] {
        let root = TestDir::new("undorebase-r5-5k-moves");
        let work = root.dir("work");
        let out = root.dir("out");
        let other = root.dir("other");
        let alias = root.join("unrelated_alias");
        if with_link {
            symlink(&other, &alias).unwrap();
        }
        let mut steps = Vec::with_capacity(MOVES + 1);
        for i in 0..MOVES {
            let from = work.join(format!("f{i:05}"));
            let to = out.join(format!("f{i:05}"));
            let b = id(10_000 + i as u64);
            let a = id(20_000 + i as u64);
            steps.push((
                Step::Moved {
                    from,
                    to,
                    before: b.clone(),
                    after: a,
                    rename_fat: false,
                },
                Some(b),
                None,
                None,
            ));
        }
        if with_link {
            steps.push((
                Step::MadeFile {
                    path: alias.join("touch"),
                    identity: id(99_999),
                },
                None,
                Some((alias.clone(), id(99_998))),
                None,
            ));
        }
        let mut journal = Journal::new();
        journal.test_push_redo(Replay::from_steps("move-5k".into(), steps.clone()));
        undoprobe::reset();
        journal.test_rebase_redone(&[], &[(work.join("f00000"), id(10_000), id(50_000))]);
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.link_index_visits, 0,
            "local with_link={with_link}: unrelated moves scan zero symlink entries"
        );
        assert_eq!(
            journal.test_redo_steps(0).unwrap()[0].1.as_ref(),
            Some(&id(50_000))
        );

        // Shared mode exercises the replay-order JSON capture + locked walk on the same 5,000-move batch.
        let runtime = root.join("runtime");
        let shared = Shared::at(runtime.clone()).unwrap();
        let doc = Doc {
            undo: vec![],
            redo: vec![StoredRedo::Ok(Replay::from_steps("move-5k".into(), steps))],
            push_gen: 1,
            job_gen: 1,
        };
        std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&doc))).unwrap();
        undoprobe::reset();
        finish_redone(
            &shared,
            Entry {
                op: "noop".into(),
                steps: vec![],
            },
            &[],
            &[(
                CompactPath::from_path(&work.join("f00000")),
                id(10_000),
                id(50_000),
            )],
            &[],
            false,
        )
        .unwrap();
        let sc = undoprobe::snapshot();
        assert_eq!(
            sc.link_index_visits, 0,
            "shared with_link={with_link}: unrelated moves scan zero symlink entries"
        );
        assert_eq!(sc.locked_read_links, 0);
    }
}

// A common-base copy list into a destination with no symlinks retains ZERO entries in SymlinkView::pending,
// even when another directory holds a symlink; overwriting 1 actual symlink retains at most 1 tombstone.
#[test]
fn r5_common_base_list_keeps_pending_link_overlay_empty_for_non_symlinks() {
    const COUNT: usize = 700;
    let root = TestDir::new("undorebase-r5-overlay-bloat");
    let history = root.join("history");
    let src = root.dir("src");
    let dst = root.dir("dst");
    let other = root.dir("other");
    let other_alias = root.join("other_alias");
    symlink(&other, &other_alias).unwrap();

    let paths: Vec<String> = (0..COUNT)
        .map(|n| {
            root.file(&format!("src/f{n:04}"), "x")
                .to_string_lossy()
                .into()
        })
        .collect();
    let entry = listed_copy(paths, dst.clone(), history);
    let mut step = entry.steps[0].clone();
    assert!(list::is_list(&step));

    let id = |ino: u64| {
        ItemIdentity::from_parts(
            7,
            ino,
            0o100000,
            1,
            (1_700_000_000, 0),
            (1_700_000_000, 0),
            None,
        )
    };
    let mut disk = DiskLinks::default();
    disk.probe_dirs(vec![other_alias.clone(), src.clone(), dst.clone()]);
    assert!(disk.has_links(), "unrelated disk symlink captured");
    let mut map = RebaseMap::split_with_links(
        std::iter::empty(),
        [
            (src.join("f0000").as_path(), &id(1), &id(2)),
            (dst.join("f0001").as_path(), &id(3), &id(4)),
        ],
        disk,
    );
    let nodes_before = map.link_trie_nodes();
    assert_eq!(map.live_link_count(), 1);
    assert!(rebase_replay_step(&mut step, None, None, None, &mut map).is_ok());
    assert_eq!(
        map.link_trie_nodes(),
        nodes_before,
        "non-symlink list destinations must insert ZERO trie nodes"
    );
    assert_eq!(map.live_link_count(), 1, "unrelated symlink stays live");

    // When dst DOES contain 1 actual symlink overwritten by f0000, only that 1 symlink is removed (zero tombstones).
    let dst_sym = dst.join("f0000");
    let _ = std::fs::remove_file(&dst_sym);
    symlink(&other, &dst_sym).unwrap();
    let mut disk2 = DiskLinks::default();
    disk2.probe_dirs(vec![other_alias, dst_sym]);
    let mut map2 = RebaseMap::split_with_links(
        std::iter::empty(),
        [(src.join("f0000").as_path(), &id(1), &id(2))],
        disk2,
    );
    let nodes_before2 = map2.link_trie_nodes();
    assert_eq!(map2.live_link_count(), 2);
    assert!(rebase_replay_step(&mut step, None, None, None, &mut map2).is_ok());
    assert_eq!(
        map2.live_link_count(),
        1,
        "only the 1 overwritten symlink is removed"
    );
    assert!(
        map2.link_trie_nodes() < nodes_before2,
        "overwritten symlink is pruned with zero tombstones retained"
    );
}
