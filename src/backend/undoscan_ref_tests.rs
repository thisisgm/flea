// Reference full-parse model for undoscan_rebase_tests.rs.
use super::super::MAX_REDOS;
use crate::backend::redo::{Folders, Replay};
use crate::backend::undo::{Entry, ItemIdentity, Step, DEPTH};
use crate::backend::undoshare::{Doc, StoredRedo};
use std::path::{Path, PathBuf};

// The operations as they were: one full parse, one walk, one full render.
pub(super) struct Reference(pub(super) Doc);

impl Reference {
    fn rebase(&mut self, pairs: &[(ItemIdentity, ItemIdentity)]) {
        for (old, new) in pairs {
            self.0
                .undo
                .iter_mut()
                .for_each(|entry| entry.rebase(old, new));
            for stored in &mut self.0.redo {
                if let StoredRedo::Ok(replay) = stored {
                    replay.rebase(old, new);
                }
            }
        }
    }

    pub(super) fn push(&mut self, entry: &Entry) {
        self.rebase(&pairs_of(entry));
        self.join(entry);
        self.0.redo.clear();
        self.0.push_gen = self.0.push_gen.wrapping_add(1);
        self.0.job_gen = self.0.job_gen.wrapping_add(1);
    }

    fn join(&mut self, entry: &Entry) {
        self.0.undo.push(entry.clone());
        if self.0.undo.len() > DEPTH {
            self.0.undo.remove(0);
        }
    }

    pub(super) fn finish_undone(
        &mut self,
        undone: Option<(Entry, Folders)>,
        changes: &[(ItemIdentity, ItemIdentity)],
        claimed: u64,
    ) {
        self.rebase(changes);
        if let Some((entry, folders)) = undone
            && self.0.push_gen == claimed
        {
            self.0.redo.extend(
                Replay::capture(entry, folders)
                    .map(|replay| replay.map_or_else(StoredRedo::Err, StoredRedo::Ok)),
            );
            if self.0.redo.len() > MAX_REDOS {
                self.0.redo.remove(0);
            }
        }
    }

    pub(super) fn finish_redone(
        &mut self,
        entry: &Entry,
        changes: &[(ItemIdentity, ItemIdentity)],
        recreated: &[(PathBuf, ItemIdentity, ItemIdentity)],
        failed: bool,
    ) {
        for (old, new) in changes {
            self.0
                .undo
                .iter_mut()
                .for_each(|entry| entry.rebase(old, new));
        }
        let mut active: Vec<(PathBuf, Vec<(ItemIdentity, ItemIdentity)>)> = Vec::new();
        for (path, old, new) in recreated {
            if let Some((_, list)) = active.iter_mut().find(|(p, _)| p == path) {
                if list.last().is_none_or(|(po, pn)| po != old || pn != new) {
                    list.push((old.clone(), new.clone()));
                }
            } else {
                active.push((path.clone(), vec![(old.clone(), new.clone())]));
            }
        }
        for stored in self.0.redo.iter_mut().rev() {
            if let StoredRedo::Ok(replay) = stored {
                let (op, mut steps) = replay.steps_data();
                for (step, input, parent, folder) in &mut steps {
                    rebase_ref_step(
                        step,
                        input.as_mut(),
                        parent.as_mut(),
                        folder.as_mut(),
                        changes,
                        &mut active,
                    );
                }
                *replay = Replay::from_steps(op, steps);
            }
        }
        if !entry.steps.is_empty() {
            self.0.push_gen = self.0.push_gen.wrapping_add(1);
            self.0.job_gen = self.0.job_gen.wrapping_add(1);
            self.join(entry);
        }
        if failed {
            self.0.redo.clear();
        }
    }
}

fn step_source_ref(step: &Step) -> Option<&Path> {
    match step {
        Step::Moved { from, .. } | Step::Copied { from, .. } | Step::Tags { path: from, .. } => {
            Some(from)
        }
        Step::Linked { source, .. } => Some(source),
        Step::Trashed(entry) => Some(&entry.original),
        _ => None,
    }
}

fn apply_ref(
    path: Option<&Path>,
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

fn move_ref(
    active: &mut Vec<(PathBuf, Vec<(ItemIdentity, ItemIdentity)>)>,
    from: &Path,
    to: &Path,
) {
    if to.strip_prefix(from).is_ok() {
        return;
    }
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

fn rebase_ref_step(
    step: &mut Step,
    input: Option<&mut ItemIdentity>,
    parent: Option<&mut (PathBuf, ItemIdentity)>,
    folder: Option<&mut ItemIdentity>,
    changes: &[(ItemIdentity, ItemIdentity)],
    active: &mut Vec<(PathBuf, Vec<(ItemIdentity, ItemIdentity)>)>,
) {
    if let Some(id) = input {
        apply_ref(
            step_source_ref(step),
            id,
            changes,
            active,
            ItemIdentity::unchanged_for_move,
        );
    }
    if let Some((path, id)) = parent {
        apply_ref(
            Some(path.as_path()),
            id,
            changes,
            active,
            ItemIdentity::same_item,
        );
    }
    if let Some(id) = folder {
        let path = match step {
            Step::Linked { path, .. } => path.parent(),
            _ => None,
        };
        apply_ref(path, id, changes, active, ItemIdentity::same_item);
    }
    match step {
        Step::Moved {
            from,
            to,
            before,
            after,
            ..
        } => {
            apply_ref(
                Some(from.as_path()),
                before,
                changes,
                active,
                ItemIdentity::unchanged_for_move,
            );
            move_ref(active, from, to);
            apply_ref(
                Some(to.as_path()),
                after,
                changes,
                active,
                ItemIdentity::unchanged_for_move,
            );
        }
        Step::Copied {
            from,
            to,
            source,
            created,
            manifest,
            ..
        } => {
            apply_ref(
                Some(from.as_path()),
                source,
                changes,
                active,
                ItemIdentity::unchanged_for_move,
            );
            if !created.is_dir() {
                apply_ref(
                    Some(to.as_path()),
                    created,
                    changes,
                    active,
                    ItemIdentity::unchanged_for_move,
                );
            } else {
                let mut renamed = created.clone();
                apply_ref(
                    Some(to.as_path()),
                    &mut renamed,
                    changes,
                    active,
                    ItemIdentity::unchanged_for_move,
                );
                if renamed != *created
                    && created.same_item(&renamed)
                    && manifest.as_ref().is_some_and(|h| h.has_records())
                {
                    *created = renamed;
                }
            }
            active.retain(|(p, _)| p != to);
        }
        Step::MadeFile { path, identity }
        | Step::MadeDir { path, identity }
        | Step::Linked { path, identity, .. } => {
            apply_ref(
                Some(path.as_path()),
                identity,
                changes,
                active,
                ItemIdentity::unchanged_for_move,
            );
            active.retain(|(p, _)| p != path);
        }
        Step::RemovedEmptyDir { path, .. } => active.retain(|(p, _)| p != path),
        Step::Trashed(entry) => {
            if let Some(dir) = &mut entry.folder {
                apply_ref(
                    entry.original.parent(),
                    dir,
                    changes,
                    active,
                    ItemIdentity::unchanged_for_move,
                );
            }
            active.retain(|(p, _)| p.strip_prefix(&entry.original).is_err());
        }
        _ => {}
    }
}

pub(super) fn recreated_of(entry: &Entry) -> Vec<(PathBuf, ItemIdentity, ItemIdentity)> {
    entry
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Moved {
                from,
                before,
                after,
                ..
            } => Some((from.clone(), before.clone(), after.clone())),
            _ => None,
        })
        .collect()
}

pub(super) fn pairs_of(entry: &Entry) -> Vec<(ItemIdentity, ItemIdentity)> {
    entry
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Moved { before, after, .. } => Some((before.clone(), after.clone())),
            _ => None,
        })
        .collect()
}
