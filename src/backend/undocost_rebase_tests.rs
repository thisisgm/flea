// Cost tests for redo rebasing, hard-link chain chasing, and CompactPath interning.
use super::{
    after_of, fixture, identity, measured, rename_entry, BASE_SECONDS, BORN_BEFORE_BASE,
    CHANGED_NANOS, DEVICE, FILE_LEN_BASE, FIXTURE_STEPS, MTIME_NANOS, NEW_FOLDER_SALT, REGULAR,
};
use crate::backend::undo::{Entry, ItemIdentity, Step};
use crate::backend::undoshare::finish_redone;
use std::path::PathBuf;

#[test]
fn a_recreated_redo_never_parses_or_rewrites_stored_undo_steps() {
    let (_sandbox, shared, _) = fixture("ucost-redo-recreated");
    let entry = Entry {
        op: "mkdir".to_string(),
        steps: vec![Step::MadeDir {
            path: PathBuf::from("/journal/new"),
            identity: identity(NEW_FOLDER_SALT, 1),
        }],
    };
    // Every recreated old identity collides with a stored undo step's inode, yet none may parse or compare.
    let recreated: Vec<_> = (0..FIXTURE_STEPS as u64)
        .map(|n| {
            (
                crate::backend::undorebase::CompactPath::from_path(std::path::Path::new(&format!(
                    "/journal/new-{n}"
                ))),
                after_of(1, n),
                identity(NEW_FOLDER_SALT, n + 2),
            )
        })
        .collect();
    let (done, counts) = measured(|| finish_redone(&shared, entry, &[], &recreated, &[], false));
    assert!(done.is_ok());
    assert_eq!(
        counts.parsed, 0,
        "recreated items never parse stored undo steps"
    );
    assert_eq!(counts.visits, 0, "recreated items skip undo steps entirely");
    assert_eq!(
        counts.compares, 0,
        "recreated items compare against zero undo identities"
    );
    assert_eq!(
        counts.capture_decodes, 0,
        "empty redo takes suffix shortcut with zero capture parses"
    );
    assert_eq!((counts.decodes, counts.renders), (1, 1));
}

// A hard-link chain of k same-inode ctime updates must chase in O(k) candidate visits, never O(k^2).
#[test]
fn same_inode_hardlink_chain_chases_in_linear_candidate_visits() {
    const CHAIN: usize = 1000;
    let at = |step: usize| {
        ItemIdentity::from_parts(
            DEVICE,
            50,
            REGULAR,
            FILE_LEN_BASE,
            (BASE_SECONDS, MTIME_NANOS),
            (BASE_SECONDS + step as i64, CHANGED_NANOS),
            Some((BASE_SECONDS as u64 - BORN_BEFORE_BASE, 0)),
        )
    };
    let pairs: Vec<_> = (0..CHAIN).map(|i| (at(i), at(i + 1))).collect();
    let map = crate::backend::undorebase::RebaseMap::new(pairs.iter().map(|(old, new)| (old, new)));
    let mut current = at(0);
    let (_, counts) = measured(|| map.moved(&mut current));
    assert_eq!(
        current,
        at(CHAIN),
        "hard-link chain resolves to final ctime identity"
    );
    assert!(
        counts.candidates <= 2 * CHAIN as u64,
        "expected linear candidate visits (<= {}), got {}",
        2 * CHAIN,
        counts.candidates,
    );

    // Cross-bucket switching (inode 50 -> 51 -> 50 -> 52) also resolves via partition_point without rescanning.
    let at_ino = |ino: u64, step: usize| {
        ItemIdentity::from_parts(
            DEVICE,
            ino,
            REGULAR,
            FILE_LEN_BASE,
            (BASE_SECONDS, MTIME_NANOS),
            (BASE_SECONDS + step as i64, CHANGED_NANOS),
            Some((BASE_SECONDS as u64 - BORN_BEFORE_BASE, 0)),
        )
    };
    let cross_pairs = [
        (at_ino(50, 0), at_ino(51, 0)),
        (at_ino(51, 0), at_ino(50, 1)),
        (at_ino(50, 1), at_ino(52, 2)),
    ];
    let cross_map =
        crate::backend::undorebase::RebaseMap::new(cross_pairs.iter().map(|(old, new)| (old, new)));
    let mut cross = at_ino(50, 0);
    let (_, cross_counts) = measured(|| cross_map.moved(&mut cross));
    assert_eq!(cross, at_ino(52, 2));
    assert_eq!(cross_counts.candidates, 3);
}

// Local Journal::rebase_redone skips building a RebaseMap when neither undo nor redo has eligible targets.
#[test]
fn local_rebase_redone_early_returns_when_no_targets_exist() {
    let mut journal = crate::backend::undo::Journal::new();
    let recreated = vec![(
        PathBuf::from("/journal/new"),
        identity(1, 1),
        identity(2, 1),
    )];
    let (_, counts) = measured(|| journal.test_rebase_redone(&[], &recreated));
    assert_eq!(
        (counts.visits, counts.compares, counts.candidates),
        (0, 0, 0)
    );

    journal.push(rename_entry());
    let (_, counts) = measured(|| journal.test_rebase_redone(&[], &recreated));
    assert_eq!(
        (counts.visits, counts.compares, counts.candidates),
        (0, 0, 0)
    );
}

// Single-pair Replay::rebase uses a direct scan with zero RebaseMap candidate probes.
#[test]
fn single_pair_replay_rebase_updates_directly_without_map_probes() {
    let (old, new) = (identity(10, 1), identity(11, 1));
    let mut replay = crate::backend::redo::Replay::from_steps(
        "copy".into(),
        vec![(
            Step::Copied {
                from: PathBuf::from("/journal/a"),
                to: PathBuf::from("/journal/b"),
                source: old.clone(),
                created: identity(12, 1),
                manifest: None,
                manifest_nonce: None,
                merge: false,
                rename_fat: false,
            },
            Some(old.clone()),
            Some((PathBuf::from("/journal"), old.clone())),
            Some(old.clone()),
        )],
    );
    let (_, counts) = measured(|| replay.rebase(&old, &new));
    let (_, steps) = replay.steps_data();
    assert_eq!(steps[0].1.as_ref(), Some(&new));
    assert_eq!(steps[0].2.as_ref().map(|(_, id)| id), Some(&new));
    assert_eq!(steps[0].3.as_ref(), Some(&new));
    assert_eq!(
        counts.candidates, 0,
        "direct single-pair rebase never builds or probes Pairs"
    );
}

// PathPool shares one Arc<Path> directory allocation across thousands of files in a deep folder.
#[test]
fn path_pool_shares_deep_directory_prefix_across_many_files() {
    let deep = format!(
        "/{}",
        (0..350)
            .map(|i| format!("d{i:08}"))
            .collect::<Vec<_>>()
            .join("/")
    );
    assert!(deep.len() >= 3400, "deep dir length {}", deep.len());
    let mut pool = crate::backend::undorebase::PathPool::default();
    let base = PathBuf::from(&deep);
    let items: Vec<_> = (0..2000)
        .map(|n| pool.intern(&base.join(format!("f{n:05}.bin"))))
        .collect();
    let first = items[0].dir();
    assert!(
        items.iter().all(|p| std::sync::Arc::ptr_eq(p.dir(), first)),
        "all files share one Arc<Path>"
    );
    let cloned = items[0].clone();
    assert!(
        std::sync::Arc::ptr_eq(cloned.dir(), first)
            && std::sync::Arc::ptr_eq(cloned.name(), items[0].name())
    );
}
