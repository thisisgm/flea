// Round 8 performance gate: persistent CoW AVL child map sharing unchanged Arc<OsString> sibling
// keys across 4,096 mutated copied leaves (plus retry pass), keeping unique backing bytes < 2 MiB.
use super::trie::{Origin, PathTrie};
use crate::backend::redo::Replay;
use crate::backend::testdir::TestDir;
use crate::backend::trash;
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

fn leaf_keep_path(root_w12: &Path, levels: usize, mask: usize) -> PathBuf {
    let mut p = root_w12.to_path_buf();
    for lvl in (1..levels).rev() {
        if ((mask >> lvl) & 1) == 0 {
            p.push(format!("W{lvl:02}"));
        } else {
            p.push(format!("W{lvl:02}_copy"));
        }
    }
    if (mask & 1) == 0 {
        p.push("A");
    } else {
        p.push("A_copy");
    }
    p.push("keep");
    p
}

// 500 distinct 64-byte vacated Absent files + 1 regular file `keep` in A, 12 nested directory copies
// (-> 4,096 leaves), then trash `keep` in ALL 4,096 leaves + changed-slice retry pass.
// Persistent CoW AVL map shares all 500 Arc<OsString> sibling keys across every mutated leaf so
// unique backing string bytes stays < 2 MiB (vs 131,370,234 bytes with BTreeMap::clone).
#[test]
fn r8_cow_4096_mutated_leaves_bounds_string_bytes_and_isolates_siblings() {
    const VACATED: usize = 500;
    const LEVELS: usize = 12;
    const LEAVES: usize = 1 << LEVELS;
    let root = TestDir::new("undorebase-r8-cow-4096");
    let runtime = root.join("runtime");
    let other = root.dir("other");
    let out_dir = root.dir("vacated_out");

    let mut chain = Vec::with_capacity(LEVELS);
    let mut cur = root.path().to_path_buf();
    for lvl in (1..=LEVELS).rev() {
        cur = cur.join(format!("W{lvl:02}"));
        chain.push(cur.clone());
    }
    let dir_a = cur.join("A");

    let mut steps = Vec::with_capacity(VACATED + LEVELS + LEAVES + 2);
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
    steps.push((
        Step::MadeFile {
            path: dir_a.join("keep"),
            identity: make_id(40_000, 0o100000),
        },
        None,
        None,
        None,
    ));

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

    // Mutate/trash `keep` in ALL 4,096 copied leaves.
    for mask in 0..LEAVES {
        let keep_path = leaf_keep_path(&chain[0], LEVELS, mask);
        steps.push((
            Step::Trashed(trash::Entry {
                uri: format!("trash:///keep_{mask}"),
                original: keep_path,
                before: Vec::new(),
                trashed_at: String::new(),
                folder: None,
            }),
            None,
            None,
            None,
        ));
    }

    let shared = Shared::at(runtime.clone()).unwrap();
    let init_doc = Doc {
        undo: vec![],
        redo: vec![StoredRedo::Ok(Replay::from_steps(
            "cow-4096".into(),
            steps.clone(),
        ))],
        push_gen: 1,
        job_gen: 1,
    };
    std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&init_doc))).unwrap();

    // Inject a changed-slice retry pass on attempt 0 to verify CoW bounds under validation & retry.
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
            "cow-4096-retry".into(),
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
        counts.max_trie_bytes > 0 && counts.max_trie_bytes < 2 * 1024 * 1024,
        "unique backing string bytes {} must stay < 2 MiB across 4,096 mutated leaves",
        counts.max_trie_bytes
    );

    // Sibling isolation: mutating `keep` in one copied leaf must leave sibling leaves untouched.
    let mut trie = PathTrie::default();
    for i in 0..VACATED {
        let name = format!("vacated_file_{i:04}_0123456789abcdef0123456789abcdef0123456789abcd");
        trie.set_nonlink(&Path::new("/root/A").join(name), Origin::Absent);
    }
    trie.set_live(
        Path::new("/root/A/keep"),
        PathBuf::from("/orig_target"),
        true,
    );
    trie.copy_subtree(Path::new("/root/A"), Path::new("/root/A_c1"), true);
    trie.copy_subtree(Path::new("/root/A"), Path::new("/root/A_c2"), true);

    trie.set_nonlink(Path::new("/root/A_c1/keep"), Origin::Absent);
    assert_eq!(trie.lookup(Path::new("/root/A_c1/keep")), None);
    assert_eq!(trie.effective_origin(Path::new("/root/A_c1/keep")), None);
    assert_eq!(
        trie.lookup(Path::new("/root/A_c2/keep")),
        Some(Path::new("/orig_target"))
    );
    assert_eq!(
        trie.lookup(Path::new("/root/A/keep")),
        Some(Path::new("/orig_target"))
    );
    assert_eq!(
        trie.effective_origin(Path::new(
            "/root/A_c1/vacated_file_0000_0123456789abcdef0123456789abcdef0123456789abcd"
        )),
        None
    );
    assert_eq!(
        trie.effective_origin(Path::new(
            "/root/A_c2/vacated_file_0499_0123456789abcdef0123456789abcdef0123456789abcd"
        )),
        None
    );
}
