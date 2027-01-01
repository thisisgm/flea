// Round 7 performance gate: copy-on-write Arc<Node> subtree sharing under nested directory-copy
// amplification and mutation isolation across copied branches.
use super::trie::{Origin, PathTrie};
use crate::backend::redo::Replay;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{copied_as, Entry, ItemIdentity, Step};
use crate::backend::undocodec::encode;
use crate::backend::undoprobe;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{
    finish_redone, on_before_finish_lock, Doc, Shared, StoredRedo, JOURNAL_FILE,
};
use crate::jsondoc::render;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn make_id(ino: u64, kind: u32) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        kind,
        16,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        None,
    )
}

// Scaled nested directory-copy amplification history (500 vacated 64-byte files moved out of A,
// followed by 12 nested directory Copied steps W1..W11 + retry capture) must share subtrees via
// copy-on-write Arc<Node> (unique nodes <= 2,000, unique bytes <= 512 KiB) and isolate mutations.
#[test]
fn r7_cow_nested_dir_copy_bounds_unique_nodes_and_isolates_mutations() {
    const VACATED: usize = 500;
    const LEVELS: usize = 12;
    let root = TestDir::new("undorebase-r7-cow-nested");
    let runtime = root.join("runtime");
    let other = root.dir("other");
    let out_dir = root.dir("vacated_out");

    // Build nested path W12/W11/.../W1/A.
    let mut chain = Vec::with_capacity(LEVELS + 1);
    let mut cur = root.path().to_path_buf();
    for lvl in (1..=LEVELS).rev() {
        cur = cur.join(format!("W{lvl:02}"));
        chain.push(cur.clone());
    }
    let dir_a = cur.join("A");

    let mut steps = Vec::with_capacity(VACATED + LEVELS + 1);
    for i in 0..VACATED {
        let name = format!("vacated_file_{i:04}_0123456789abcdef0123456789abcdef0123456789abcd");
        assert!(name.len() >= 64);
        let b = make_id(10_000 + i as u64, 0o100000);
        let a = make_id(20_000 + i as u64, 0o100000);
        steps.push((
            Step::Moved {
                from: dir_a.join(&name),
                to: out_dir.join(&name),
                before: b.clone(),
                after: a,
                rename_fat: false,
            },
            Some(b),
            None,
            None,
        ));
    }
    // 12 nested directory copies: A -> W01/A_copy, W01 -> W02/W01_copy, ..., W11 -> W12/W11_copy.
    let src_dir_id = make_id(50_000, 0o040000);
    let dst_dir_id = make_id(60_000, 0o040000);
    steps.push((
        copied_as(
            &dir_a,
            &cur.join("A_copy"),
            src_dir_id.clone(),
            dst_dir_id.clone(),
        ),
        Some(src_dir_id.clone()),
        None,
        None,
    ));
    for idx in (1..LEVELS).rev() {
        let src_w = &chain[idx];
        let parent_w = &chain[idx - 1];
        let copy_name = format!("{}_copy", src_w.file_name().unwrap().to_str().unwrap());
        steps.push((
            copied_as(
                src_w,
                &parent_w.join(copy_name),
                src_dir_id.clone(),
                dst_dir_id.clone(),
            ),
            Some(src_dir_id.clone()),
            None,
            None,
        ));
    }

    let shared = Shared::at(runtime.clone()).unwrap();
    let init_doc = Doc {
        undo: vec![],
        redo: vec![StoredRedo::Ok(Replay::from_steps(
            "nested-cow".into(),
            steps.clone(),
        ))],
        push_gen: 1,
        job_gen: 1,
    };
    std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&init_doc))).unwrap();

    // Inject a retry capture on attempt 0 to verify CoW bounds hold across retries too.
    let retry_alias = root.join("retry_alias");
    symlink(&other, &retry_alias).unwrap();
    let mut retry_steps = steps;
    retry_steps.push((
        Step::MadeFile {
            path: retry_alias.join("probe"),
            identity: make_id(99_001, 0o100000),
        },
        None,
        Some((retry_alias.clone(), make_id(99_002, 0o040000))),
        None,
    ));
    let retry_text = render(&encode(&Doc {
        undo: vec![],
        redo: vec![StoredRedo::Ok(Replay::from_steps(
            "nested-cow-retry".into(),
            retry_steps,
        ))],
        push_gen: 2,
        job_gen: 2,
    }));
    let _hook = on_before_finish_lock(move |dir, attempt| {
        if attempt == 0 {
            std::fs::write(dir.join(JOURNAL_FILE), &retry_text).unwrap();
        }
    });

    undoprobe::reset();
    finish_redone(
        &shared,
        Entry {
            op: "noop".into(),
            steps: vec![],
        },
        &[],
        &[(
            CompactPath::from_path(&root.join("trigger")),
            make_id(1, 0o100000),
            make_id(2, 0o100000),
        )],
        &[],
        false,
    )
    .unwrap();
    let counts = undoprobe::snapshot();
    assert!(
        counts.max_trie_nodes > 0 && counts.max_trie_nodes <= 2_000,
        "unique backing trie nodes {} must be in 1..=2000 (not 2,048,000 exponential clones)",
        counts.max_trie_nodes
    );
    assert!(
        counts.max_trie_bytes > 0 && counts.max_trie_bytes <= 512 * 1024,
        "unique backing trie bytes {} must be <= 512 KiB (not 131 MB exponential clones)",
        counts.max_trie_bytes
    );

    // Direct CoW mutation isolation: mutating a child in copy_1 must leave src and copy_2 unchanged.
    let mut trie = PathTrie::default();
    trie.set_live(
        Path::new("/root/src/sub/link_a"),
        PathBuf::from("/target_1"),
        false,
    );
    trie.set_live(
        Path::new("/root/src/sub/link_b"),
        PathBuf::from("/target_2"),
        false,
    );
    trie.copy_subtree(Path::new("/root/src"), Path::new("/root/copy_1"), true);
    trie.copy_subtree(Path::new("/root/src"), Path::new("/root/copy_2"), true);
    let (nodes_shared, _, _) = trie.unique_backing_stats();

    trie.set_live(
        Path::new("/root/copy_1/sub/link_a"),
        PathBuf::from("/target_mutated"),
        true,
    );
    trie.remove_live(Path::new("/root/copy_1/sub/link_b"));
    trie.set_nonlink(Path::new("/root/copy_1/sub/file_x"), Origin::Absent);

    assert_eq!(
        trie.lookup(Path::new("/root/copy_1/sub/link_a")),
        Some(Path::new("/target_mutated"))
    );
    assert_eq!(trie.lookup(Path::new("/root/copy_1/sub/link_b")), None);
    assert_eq!(
        trie.effective_origin(Path::new("/root/copy_1/sub/file_x")),
        None
    );
    assert_eq!(
        trie.lookup(Path::new("/root/copy_2/sub/link_a")),
        Some(Path::new("/target_1"))
    );
    assert_eq!(
        trie.lookup(Path::new("/root/copy_2/sub/link_b")),
        Some(Path::new("/target_2"))
    );
    assert_eq!(
        trie.effective_origin(Path::new("/root/copy_2/sub/file_x")),
        Some(PathBuf::from("/root/src/sub/file_x"))
    );
    assert_eq!(
        trie.lookup(Path::new("/root/src/sub/link_a")),
        Some(Path::new("/target_1"))
    );
    assert_eq!(
        trie.lookup(Path::new("/root/src/sub/link_b")),
        Some(Path::new("/target_2"))
    );
    assert!(
        nodes_shared <= 10,
        "shared copies should keep minimal unique backing nodes ({nodes_shared})"
    );
}
