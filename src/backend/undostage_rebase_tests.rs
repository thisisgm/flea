// Batched and split rebase equivalence tests split from undostage_tests.rs.
use super::{
    empty, lcg, path, small_identity, small_step, ENTRIES_PER_DOC, LCG_SEED, MAX_PAIRS_PER_BATCH,
    REBASE_ROUNDS, REDO_STEPS, STEPS_PER_ENTRY,
};
use crate::backend::redo::Replay;
use crate::backend::undo::{Entry, ItemIdentity, Step};
use crate::backend::undocodec::encode;
use crate::backend::undorebase::RebaseMap;
use crate::backend::undoshare::{Doc, StoredRedo};
use crate::error::FleaError;
use crate::jsondoc::render;
use std::path::PathBuf;

#[test]
fn one_batched_rebase_equals_one_rebase_per_pair() {
    let mut state = LCG_SEED;
    for round in 0..REBASE_ROUNDS {
        let mut doc = empty();
        for _ in 0..ENTRIES_PER_DOC {
            doc.undo.push(Entry {
                op: "op".to_string(),
                steps: (0..STEPS_PER_ENTRY)
                    .map(|_| small_step(&mut state))
                    .collect(),
            });
            let saved = (0..REDO_STEPS)
                .map(|_| {
                    (
                        small_step(&mut state),
                        Some(small_identity(&mut state)),
                        Some((path("/p"), small_identity(&mut state))),
                        Some(small_identity(&mut state)),
                    )
                })
                .collect();
            doc.redo
                .push(StoredRedo::Ok(Replay::from_steps("op".to_string(), saved)));
        }
        let pairs: Vec<_> = (0..1 + round % MAX_PAIRS_PER_BATCH)
            .map(|_| (small_identity(&mut state), small_identity(&mut state)))
            .collect();
        let mut sequential = Doc {
            undo: doc.undo.clone(),
            redo: Vec::new(),
            push_gen: 0,
            job_gen: 0,
        };
        sequential.redo = doc
            .redo
            .iter()
            .map(|r| match r {
                StoredRedo::Ok(replay) => {
                    let (op, steps) = replay.steps_data();
                    StoredRedo::Ok(Replay::from_steps(op, steps))
                }
                StoredRedo::Err(e) => StoredRedo::Err(FleaError {
                    where_: e.where_.clone(),
                    path: e.path.clone(),
                    msg: e.msg.clone(),
                }),
            })
            .collect();
        for (old, new) in &pairs {
            for entry in &mut sequential.undo {
                entry.rebase(old, new);
            }
            for stored in &mut sequential.redo {
                if let StoredRedo::Ok(replay) = stored {
                    replay.rebase(old, new);
                }
            }
        }
        let mut map = RebaseMap::new(pairs.iter().map(|(old, new)| (old, new)));
        for entry in &mut doc.undo {
            entry.rebase_with(&mut |id| map.moved(id));
        }
        for stored in doc.redo.iter_mut().rev() {
            if let StoredRedo::Ok(replay) = stored {
                assert!(replay.rebase_redo(&mut map).is_ok());
            }
        }
        assert_eq!(
            render(&encode(&doc)),
            render(&encode(&sequential)),
            "round {}",
            round
        );
    }
}

fn ref_apply_split(
    path: Option<&std::path::Path>,
    id: &mut ItemIdentity,
    changes: &[(ItemIdentity, ItemIdentity)],
    active: &[(PathBuf, Vec<(ItemIdentity, ItemIdentity)>)],
    matches: fn(&ItemIdentity, &ItemIdentity) -> bool,
) {
    let mut moved = false;
    for (old, new) in changes {
        if matches(id, old) {
            *id = new.clone();
            moved = true;
        }
    }
    if moved {
        return;
    }
    let Some(path) = path else { return };
    if let Some((_, list)) = active.iter().find(|(p, _)| p == path)
        && let Some((_, new)) = list.iter().rev().find(|(old, _)| matches(id, old))
    {
        *id = new.clone();
    }
}

#[test]
fn one_split_rebase_matches_reference_for_changes_and_recreated() {
    let mut state = LCG_SEED.wrapping_add(97);
    let paths = [
        path("/f"),
        path("/t"),
        path("/m"),
        path("/d"),
        path("/l"),
        path("/s"),
        path("/p"),
        path("/a"),
    ];
    for round in 0..REBASE_ROUNDS {
        let mut doc = empty();
        for _ in 0..ENTRIES_PER_DOC {
            doc.undo.push(Entry {
                op: "op".to_string(),
                steps: (0..STEPS_PER_ENTRY)
                    .map(|_| small_step(&mut state))
                    .collect(),
            });
            let saved = (0..REDO_STEPS)
                .map(|_| {
                    (
                        small_step(&mut state),
                        Some(small_identity(&mut state)),
                        Some((path("/p"), small_identity(&mut state))),
                        Some(small_identity(&mut state)),
                    )
                })
                .collect();
            doc.redo
                .push(StoredRedo::Ok(Replay::from_steps("op".to_string(), saved)));
        }
        let changes: Vec<_> = (0..round % MAX_PAIRS_PER_BATCH)
            .map(|_| (small_identity(&mut state), small_identity(&mut state)))
            .collect();
        let recreated: Vec<_> = (0..1 + (round / 2) % MAX_PAIRS_PER_BATCH)
            .map(|_| {
                (
                    paths[lcg(&mut state) as usize % paths.len()].clone(),
                    small_identity(&mut state),
                    small_identity(&mut state),
                )
            })
            .collect();
        let mut expected = Doc {
            undo: doc.undo.clone(),
            redo: Vec::new(),
            push_gen: 0,
            job_gen: 0,
        };
        expected.redo = doc
            .redo
            .iter()
            .map(|r| match r {
                StoredRedo::Ok(replay) => {
                    let (op, steps) = replay.steps_data();
                    StoredRedo::Ok(Replay::from_steps(op, steps))
                }
                StoredRedo::Err(e) => StoredRedo::Err(FleaError {
                    where_: e.where_.clone(),
                    path: e.path.clone(),
                    msg: e.msg.clone(),
                }),
            })
            .collect();
        for (old, new) in &changes {
            for entry in &mut expected.undo {
                entry.rebase(old, new);
            }
        }
        let mut active: Vec<(PathBuf, Vec<(ItemIdentity, ItemIdentity)>)> = Vec::new();
        for (p, old, new) in &recreated {
            if let Some((_, list)) = active.iter_mut().find(|(ap, _)| ap == p) {
                if list.last().is_none_or(|(po, pn)| po != old || pn != new) {
                    list.push((old.clone(), new.clone()));
                }
            } else {
                active.push((p.clone(), vec![(old.clone(), new.clone())]));
            }
        }
        for stored in expected.redo.iter_mut().rev() {
            if let StoredRedo::Ok(replay) = stored {
                let (op, mut steps) = replay.steps_data();
                for (step, input, parent, folder) in &mut steps {
                    let src_path = match &*step {
                        Step::Moved { from, .. } | Step::Copied { from, .. } => {
                            Some(from.as_path())
                        }
                        Step::Linked { source, .. } => Some(source.as_path()),
                        _ => None,
                    };
                    if let Some(id) = input {
                        ref_apply_split(
                            src_path,
                            id,
                            &changes,
                            &active,
                            ItemIdentity::unchanged_for_move,
                        );
                    }
                    if let Some((p, id)) = parent {
                        ref_apply_split(
                            Some(p.as_path()),
                            id,
                            &changes,
                            &active,
                            ItemIdentity::same_item,
                        );
                    }
                    if let Some(id) = folder {
                        let p = match step {
                            Step::Linked { path, .. } => path.parent(),
                            _ => None,
                        };
                        ref_apply_split(p, id, &changes, &active, ItemIdentity::same_item);
                    }
                    match step {
                        Step::Moved {
                            from,
                            to,
                            before,
                            after,
                            ..
                        } => {
                            let (from, to) = (from.as_path(), to.as_path());
                            ref_apply_split(
                                Some(from),
                                before,
                                &changes,
                                &active,
                                ItemIdentity::unchanged_for_move,
                            );
                            if to.strip_prefix(from).is_err() {
                                let mut moved = Vec::new();
                                active.retain(|(p, list)| match p.strip_prefix(from) {
                                    Ok(rel) => {
                                        let dest = if rel.as_os_str().is_empty() {
                                            to.to_path_buf()
                                        } else {
                                            to.join(rel)
                                        };
                                        moved.push((dest, list.clone()));
                                        false
                                    }
                                    Err(_) => true,
                                });
                                active.retain(|(p, _)| p.strip_prefix(to).is_err());
                                active.extend(moved);
                            }
                            ref_apply_split(
                                Some(to),
                                after,
                                &changes,
                                &active,
                                ItemIdentity::unchanged_for_move,
                            );
                        }
                        Step::Copied {
                            from,
                            to,
                            source,
                            created,
                            ..
                        } => {
                            ref_apply_split(
                                Some(from.as_path()),
                                source,
                                &changes,
                                &active,
                                ItemIdentity::unchanged_for_move,
                            );
                            ref_apply_split(
                                Some(to.as_path()),
                                created,
                                &changes,
                                &active,
                                ItemIdentity::unchanged_for_move,
                            );
                            active.retain(|(p, _)| p != to);
                        }
                        Step::MadeFile { path, identity }
                        | Step::MadeDir { path, identity }
                        | Step::Linked { path, identity, .. } => {
                            ref_apply_split(
                                Some(path.as_path()),
                                identity,
                                &changes,
                                &active,
                                ItemIdentity::unchanged_for_move,
                            );
                            active.retain(|(p, _)| p != path);
                        }
                        _ => {}
                    }
                }
                *replay = Replay::from_steps(op, steps);
            }
        }
        let mut map = RebaseMap::split(
            changes.iter().map(|(old, new)| (old, new)),
            recreated
                .iter()
                .map(|(p, old, new)| (p.as_path(), old, new)),
        );
        if map.has_changes() {
            for entry in &mut doc.undo {
                entry.rebase_with(&mut |id| map.moved(id));
            }
        }
        for stored in doc.redo.iter_mut().rev() {
            if let StoredRedo::Ok(replay) = stored {
                assert!(replay.rebase_redo(&mut map).is_ok());
            }
        }
        assert_eq!(
            render(&encode(&doc)),
            render(&encode(&expected)),
            "round {}",
            round
        );
    }
}
