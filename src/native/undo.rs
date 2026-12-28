//! The session's undo and redo journal. Undoing a step yields the step that redoes it, so both directions
//! run the same code.
use super::platform::{path_key, Os, Platform};
use super::trash;
use super::tree;
use crate::json::escape;
use std::path::PathBuf;

const MAX_ENTRIES: usize = 64;

#[derive(Clone, Debug)]
pub enum Step {
    /// `path` is new: a folder, a file, a copy, a link or a pasted image.
    Created {
        path: PathBuf,
    },
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    Trashed {
        original: PathBuf,
    },
}

struct Entry {
    op: &'static str,
    steps: Vec<Step>,
}

#[derive(Default)]
pub struct Journal {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

impl Journal {
    pub fn record(&mut self, op: &'static str, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.redo.clear();
        self.undo.push(Entry { op, steps });
        if self.undo.len() > MAX_ENTRIES {
            self.undo.remove(0);
        }
    }

    pub fn undo(&mut self) -> (String, bool) {
        Self::turn("undone", &mut self.undo, &mut self.redo)
    }

    pub fn redo(&mut self) -> (String, bool) {
        Self::turn("redone", &mut self.redo, &mut self.undo)
    }

    fn turn(reply: &str, from: &mut Vec<Entry>, to: &mut Vec<Entry>) -> (String, bool) {
        let Some(entry) = from.pop() else {
            return (format!(r#"{{"t":"{reply}","op":"","ok":false}}"#), false);
        };
        let (steps, ok) = invert(entry.steps);
        if !steps.is_empty() {
            to.push(Entry {
                op: entry.op,
                steps,
            });
        }
        (
            format!(r#"{{"t":"{reply}","op":"{}","ok":{ok}}}"#, escape(entry.op)),
            ok,
        )
    }
}

/// Takes every step back, last first, and answers the steps that put it all back again.
fn invert(steps: Vec<Step>) -> (Vec<Step>, bool) {
    let mut done = Vec::with_capacity(steps.len());
    let mut ok = true;
    // One scan of the trash serves the whole entry.
    let mut bin = None;
    // Neighbouring new items go to the trash in one call.
    let mut fresh: Vec<PathBuf> = Vec::new();
    let discard = |fresh: &mut Vec<PathBuf>, done: &mut Vec<Step>, ok: &mut bool| {
        let paths = std::mem::take(fresh);
        if paths.is_empty() {
            return;
        }
        *ok &= Os::trash(&paths).is_ok();
        let gone = paths
            .into_iter()
            .filter(|path| path.symlink_metadata().is_err());
        done.extend(gone.map(|original| Step::Trashed { original }));
    };
    for step in steps.into_iter().rev() {
        if !matches!(step, Step::Created { .. }) {
            discard(&mut fresh, &mut done, &mut ok);
        }
        match step {
            Step::Created { path } => {
                if path.symlink_metadata().is_ok() {
                    fresh.push(path);
                }
            }
            Step::Moved { from, to } => {
                // A case-only rename finds its own file at the old name.
                let free = from.symlink_metadata().is_err() || path_key(&from) == path_key(&to);
                if free && tree::relocate(&to, &from).is_ok() {
                    done.push(Step::Moved { from: to, to: from });
                } else {
                    ok = false;
                }
            }
            Step::Trashed { original } => {
                let bin = bin.get_or_insert_with(trash::newest_by_original);
                match bin
                    .remove(&path_key(&original))
                    .map(|item| trash::restore(&item))
                {
                    Some(Ok(path)) => done.push(Step::Created { path }),
                    _ => ok = false,
                }
            }
        }
    }
    discard(&mut fresh, &mut done, &mut ok);
    (done, ok)
}
