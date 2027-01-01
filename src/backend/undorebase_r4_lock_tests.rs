// Lock-freedom, capture-retry exhaustion, and remote-mount safety tests for DiskLinks + finish_redone.
use crate::backend::iomount;
use crate::backend::link::LinkKind;
use crate::backend::redo::Replay;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undoprobe;
use crate::backend::undorebase::{CompactPath, DiskLinks};
use crate::backend::undoshare::{
    finish_redone, on_before_finish_lock, Doc, Shared, StoredRedo, JOURNAL_FILE,
};
use crate::jsondoc::render;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

fn id(ino: u64, kind: u32) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        kind,
        16,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        Some((1_700_000_000, 0)),
    )
}
fn reg(ino: u64) -> ItemIdentity {
    id(ino, 0o100000)
}
fn dir(ino: u64) -> ItemIdentity {
    id(ino, 0o040000)
}
fn link_id(ino: u64) -> ItemIdentity {
    id(ino, 0o120000)
}

// Every disk read_link call runs strictly outside undosharelock (both SharedFast and SharedFallback),
// including when another window rewrites undo-journal with a brand-new symlinked path between pre-capture and lock.
#[test]
fn r4_zero_read_link_under_undosharelock_and_concurrent_retry() {
    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r4-lockfree");
        let dir_a = root.dir("A");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();
        let runtime = root.join("runtime");
        let shared = Shared::at(runtime.clone()).unwrap();
        let (d40, d41) = (dir(40), dir(41));

        let initial = Doc {
            undo: vec![],
            redo: vec![],
            push_gen: 1,
            job_gen: 1,
        };
        std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&initial))).unwrap();

        let injected = Doc {
            undo: vec![],
            redo: vec![StoredRedo::Ok(Replay::from_steps(
                "link".into(),
                vec![(
                    Step::Linked {
                        path: alias.join("one"),
                        identity: link_id(1),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((alias.clone(), link_id(2))),
                    Some(d40.clone()),
                )],
            ))],
            push_gen: 2,
            job_gen: 2,
        };
        let mut injected_text = render(&encode(&injected));
        if fallback {
            injected_text = format!(" {}", injected_text.trim_start());
        }
        let _hook = on_before_finish_lock(move |dir, attempt| {
            if attempt == 0 {
                std::fs::write(dir.join(JOURNAL_FILE), &injected_text).unwrap();
            }
        });

        let empty = Entry {
            op: "noop".into(),
            steps: vec![],
        };
        let recreated = vec![(CompactPath::from_path(&dir_a), d40.clone(), d41.clone())];
        undoprobe::reset();
        finish_redone(&shared, empty, &[], &recreated, &[], false).unwrap();
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.locked_read_links, 0,
            "fallback={fallback}: zero read_link under undosharelock"
        );
        assert!(
            counts.disk_read_links > 0,
            "fallback={fallback}: disk pre-capture probed outside lock"
        );
        assert_eq!(
            counts.decodes,
            if fallback { 2 } else { 1 },
            "fallback={fallback}: exact decode pass count"
        );

        let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
        let StoredRedo::Ok(replay) = &after.redo[0] else {
            panic!("expected ok replay")
        };
        assert_eq!(
            replay.steps_data().1[0].3.as_ref(),
            Some(&d41),
            "fallback={fallback}: concurrent retry resolved alias -> A"
        );
    }
}

// Appending a link under a different existing alias on EVERY capture attempt (0, 1, 2) must validate
// the final attempt too: never commit an unchecked stale D0 redo snapshot and always preserve the landed undo entry.
#[test]
fn r5_capture_retry_validates_final_attempt_and_preserves_undo_on_exhaustion() {
    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r5-retry-exhaust");
        let dir_a = root.dir("A");
        let aliases: Vec<PathBuf> = (0..3)
            .map(|i| {
                let p = root.join(&format!("alias_{i}_{}", "x".repeat(i + 1)));
                symlink(&dir_a, &p).unwrap();
                p
            })
            .collect();
        let runtime = root.join("runtime");
        let shared = Shared::at(runtime.clone()).unwrap();
        let (d40, d41) = (dir(40), dir(41));

        let initial = Doc {
            undo: vec![],
            redo: vec![],
            push_gen: 1,
            job_gen: 1,
        };
        std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&initial))).unwrap();

        let docs: Vec<String> = aliases
            .iter()
            .enumerate()
            .map(|(i, alias)| {
                let doc = Doc {
                    undo: vec![],
                    redo: vec![StoredRedo::Ok(Replay::from_steps(
                        format!("link-{i}"),
                        vec![(
                            Step::Linked {
                                path: alias.join("one"),
                                identity: link_id(10 + i as u64),
                                source: root.join("s"),
                                kind: LinkKind::Hard,
                            },
                            Some(reg(9)),
                            Some((alias.clone(), link_id(20 + i as u64))),
                            Some(d40.clone()),
                        )],
                    ))],
                    push_gen: 2 + i as u64,
                    job_gen: 2 + i as u64,
                };
                let text = render(&encode(&doc));
                if fallback {
                    format!(" {}", text.trim_start())
                } else {
                    text
                }
            })
            .collect();

        let _hook = on_before_finish_lock(move |dir, attempt| {
            if let Some(text) = docs.get(attempt) {
                std::fs::write(dir.join(JOURNAL_FILE), text).unwrap();
            }
        });

        let landed = Entry {
            op: "mkdir".into(),
            steps: vec![Step::MadeDir {
                path: dir_a.clone(),
                identity: d41.clone(),
            }],
        };
        let recreated = vec![(CompactPath::from_path(&dir_a), d40.clone(), d41.clone())];
        undoprobe::reset();
        finish_redone(&shared, landed.clone(), &[], &recreated, &[], false).unwrap();
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.locked_read_links, 0,
            "fallback={fallback}: zero read_link under undosharelock"
        );
        assert!(
            counts.disk_read_links > 0,
            "fallback={fallback}: unlocked capture ran before exhaustion"
        );

        let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert_eq!(
            after.undo,
            vec![landed],
            "fallback={fallback}: already-landed undo entry must be preserved"
        );
        assert!(
            after.redo.is_empty(),
            "fallback={fallback}: unchecked stale D0 redo must never be committed"
        );
    }

    // If the final attempt changes the journal using an ALREADY-probed alias, validation succeeds and commits D1.
    let root = TestDir::new("undorebase-r5-retry-final-ok");
    let dir_a = root.dir("A");
    let alias0 = root.join("alias0");
    let alias1 = root.join("alias1");
    symlink(&dir_a, &alias0).unwrap();
    symlink(&dir_a, &alias1).unwrap();
    let runtime = root.join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let (d40, d41) = (dir(40), dir(41));
    std::fs::write(
        runtime.join(JOURNAL_FILE),
        render(&encode(&Doc {
            undo: vec![],
            redo: vec![],
            push_gen: 1,
            job_gen: 1,
        })),
    )
    .unwrap();
    let make_doc = |alias: &PathBuf, g: u64| {
        render(&encode(&Doc {
            undo: vec![],
            redo: vec![StoredRedo::Ok(Replay::from_steps(
                format!("link-{g}"),
                vec![(
                    Step::Linked {
                        path: alias.join("one"),
                        identity: link_id(g),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((alias.clone(), link_id(100 + g))),
                    Some(d40.clone()),
                )],
            ))],
            push_gen: g,
            job_gen: g,
        }))
    };
    let docs = [
        make_doc(&alias0, 2),
        make_doc(&alias1, 3),
        make_doc(&alias1, 4),
    ];
    let _hook = on_before_finish_lock(move |dir, attempt| {
        if let Some(text) = docs.get(attempt) {
            std::fs::write(dir.join(JOURNAL_FILE), text).unwrap();
        }
    });
    let landed = Entry {
        op: "mkdir".into(),
        steps: vec![Step::MadeDir {
            path: dir_a.clone(),
            identity: d41.clone(),
        }],
    };
    undoprobe::reset();
    finish_redone(
        &shared,
        landed.clone(),
        &[],
        &[(CompactPath::from_path(&dir_a), d40, d41.clone())],
        &[],
        false,
    )
    .unwrap();
    assert_eq!(undoprobe::snapshot().locked_read_links, 0);
    let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
    assert_eq!(after.undo, vec![landed]);
    let StoredRedo::Ok(r) = &after.redo[0] else {
        panic!("expected rebased redo")
    };
    assert_eq!(
        r.steps_data().1[0].3.as_ref(),
        Some(&d41),
        "covered final-attempt alias commits rebased D1"
    );
}

#[path = "undorebase_r4_lock_b_tests.rs"]
mod b;
