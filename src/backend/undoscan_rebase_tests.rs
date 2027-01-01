// Reference model and sequence property/regression tests split from undoscan_tests.rs.
use super::{accepted, full, FILES, INODES, LENGTHS};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Step};
use crate::backend::undocodec::decode;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{
    claim_redo, claim_undo, finish_redone, finish_undone, push_entry, Doc, Shared, JOURNAL_FILE,
};
use crate::backend::undostage::{read, Read};
use proptest::prelude::*;
use std::path::Path;

#[path = "undoscan_ref_tests.rs"]
mod ref_model;
use ref_model::{pairs_of, recreated_of, Reference};

// Real files of the sandbox besides invented items, so a captured replay holds identities a later move can name.
fn pick(root: &Path, draw: u64) -> ItemIdentity {
    if draw.is_multiple_of(3) {
        return ItemIdentity::inspect(&root.join(format!("f{}", draw as usize / 3 % FILES)))
            .unwrap();
    }
    let born = [None, Some((1, 1)), Some((2, 2))][(draw >> 8) as usize % 3];
    ItemIdentity::from_parts(
        1,
        (draw >> 16) % INODES,
        0o100000,
        (draw >> 24) % LENGTHS,
        (0, 0),
        (0, 0),
        born,
    )
}

fn small_entry(root: &Path, draws: &[u64]) -> Entry {
    let steps = draws
        .iter()
        .map(|&draw| {
            let path = root.join(format!("f{}", draw as usize / 5 % FILES));
            let (id, other) = (pick(root, draw >> 3), pick(root, draw >> 9));
            match draw % 5 {
                0 | 1 => Step::Moved {
                    from: path,
                    to: root.join("a \"b\" \u{e9}"),
                    before: id,
                    after: other,
                    rename_fat: draw & 64 != 0,
                },
                2 => Step::Copied {
                    from: path,
                    to: root.join("copy"),
                    source: id,
                    created: other,
                    manifest: None,
                    manifest_nonce: Some(draw),
                    merge: false,
                    rename_fat: false,
                },
                3 => Step::MadeDir { path, identity: id },
                _ => Step::Tags {
                    path,
                    before: None,
                    after: Some(vec![82, 101]),
                    dev: 1,
                    ino: draw,
                    born: None,
                    generation: None,
                },
            }
        })
        .collect();
    Entry {
        op: "op \"x\"".into(),
        steps,
    }
}

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    // Push, undo, redo and their moves in any order leave the bytes the full parse and render left.
    #[test]
    fn any_sequence_of_operations_writes_the_bytes_the_full_render_wrote(
        ops in proptest::collection::vec((0u8..6, proptest::collection::vec(any::<u64>(), 1..4), any::<bool>()), 1..24),
    ) {
        let sandbox = TestDir::new("undoscan-sequence");
        for n in 0..FILES {
            std::fs::write(sandbox.path().join(format!("f{n}")), "x").unwrap();
        }
        let runtime = sandbox.path().join("runtime");
        let shared = Shared::at(runtime.clone()).unwrap();
        let mut old = Reference(Doc { undo: Vec::new(), redo: Vec::new(), push_gen: 0, job_gen: 0 });
        for (op, draws, flag) in ops {
            let entry = small_entry(sandbox.path(), &draws);
            let changes = pairs_of(&small_entry(sandbox.path(), &draws.iter().map(|draw| draw.rotate_left(20)).collect::<Vec<_>>()));
            let recreated = recreated_of(&small_entry(sandbox.path(), &draws.iter().map(|draw| draw.rotate_left(41)).collect::<Vec<_>>()));
            match op {
                0..=2 => {
                    prop_assert!(push_entry(&shared, &entry).is_ok());
                    old.push(&entry);
                }
                3 | 4 => {
                    let claimed = claim_undo(&shared).unwrap();
                    prop_assert_eq!(claimed.as_ref().map(|(entry, _)| entry), old.0.undo.last());
                    let Some((undone, claimed)) = claimed else { continue };
                    old.0.undo.pop();
                    old.0.job_gen += 1;
                    if flag && op == 4 {
                        // Another window files an operation between the claim and its finish.
                        prop_assert!(push_entry(&shared, &entry).is_ok());
                        old.push(&entry);
                    }
                    let spent = (op == 3 || flag).then_some(undone);
                    finish_undone(&shared, spent.clone().map(|entry| (entry, Vec::new())), &changes, claimed).unwrap();
                    old.finish_undone(spent.map(|entry| (entry, Vec::new())), &changes, claimed);
                }
                _ => {
                    let claimed = claim_redo(&shared).unwrap();
                    prop_assert_eq!(claimed.is_some(), old.0.redo.pop().is_some());
                    if claimed.is_none() { continue }
                    old.0.job_gen += 1;
                    let redone = if draws.len() > 2 { Entry { op: "none".into(), steps: Vec::new() } } else { entry };
                    let compact: Vec<_> = recreated.iter().map(|(p, o, n)| (CompactPath::from_path(p), o.clone(), n.clone())).collect();
                    finish_redone(&shared, redone.clone(), &changes, &compact, &[], flag).unwrap();
                    old.finish_redone(&redone, &changes, &recreated, flag);
                }
            }
            prop_assert_eq!(std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap(), full(&old.0));
        }
    }
}

// Three entries of the writer's own bytes, the newest a rename.
fn history(root: &Path) -> String {
    let undo = (0..3)
        .map(|n| small_entry(root, &[n * 5, n * 5 + 2, n * 5 + 3, n * 5 + 4]))
        .collect();
    full(&Doc {
        undo,
        redo: Vec::new(),
        push_gen: 3,
        job_gen: 3,
    })
}

// A cut or altered record anywhere in the file, however old, refuses the push and keeps every byte.
#[test]
fn a_damaged_older_entry_refuses_the_push_and_keeps_the_file() {
    let sandbox = TestDir::new("undoscan-damage");
    for n in 0..FILES {
        std::fs::write(sandbox.path().join(format!("f{n}")), "x").unwrap();
    }
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let journal = runtime.join(JOURNAL_FILE);
    let whole = history(sandbox.path());
    let mkdir = small_entry(sandbox.path(), &[3]);
    std::fs::write(&journal, &whole).unwrap();
    assert!(
        push_entry(&shared, &mkdir).is_ok(),
        "the whole history takes the push"
    );
    let mut texts: Vec<String> = (1..whole.len() - 1)
        .step_by(97)
        .filter(|at| whole.is_char_boundary(*at))
        .map(|at| whole[..at].to_string())
        .collect();
    for (good, bad) in [
        ("\"from\": \"/", "\"from\": \""),
        ("\"k\": \"md\"", "\"k\": \"local\""),
        ("\"k\": 32768", "\"k\": 32769"),
        ("\"born\": null", "\"born\": nil"),
        ("\"steps\": [", "\"future\": 1,\n      \"steps\": ["),
        ("\"v\": 3", "\"v\": 4"),
        ("\"nonce\": ", "\"nonce\": -"),
    ] {
        assert!(whole.contains(good), "{good}");
        texts.push(whole.replacen(good, bad, 1));
    }
    for text in texts {
        std::fs::write(&journal, &text).unwrap();
        assert!(
            push_entry(&shared, &mkdir).is_err(),
            "a push took a damaged history:\n{text}"
        );
        assert_eq!(
            std::fs::read_to_string(&journal).unwrap(),
            text,
            "a refused push changed the file"
        );
    }
}

// Another version or spelling the parse reads is taken by the parse, and the push writes this writer's form of it.
#[test]
fn an_older_version_and_another_spelling_still_take_the_push() {
    let sandbox = TestDir::new("undoscan-spelling");
    for n in 0..FILES {
        std::fs::write(sandbox.path().join(format!("f{n}")), "x").unwrap();
    }
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let whole = history(sandbox.path());
    let mkdir = small_entry(sandbox.path(), &[3]);
    for text in [
        whole.replacen("\"v\": 3", "\"v\": 2", 1),
        whole.replace('\n', "\n "),
        whole.trim_end().to_string(),
        whole.replacen("\"op\"", "\"\\u006fp\"", 1),
    ] {
        assert!(
            !accepted(&text) && matches!(read(&text), Read::Doc(..)),
            "only the parse takes it:\n{text}"
        );
        std::fs::write(runtime.join(JOURNAL_FILE), &text).unwrap();
        assert!(push_entry(&shared, &mkdir).is_ok());
        let mut old = Reference(decode(&whole).unwrap());
        old.push(&mkdir);
        assert_eq!(
            std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap(),
            full(&old.0)
        );
    }
}
