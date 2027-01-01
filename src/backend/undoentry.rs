// Journal entry, reversal summary, and undo claim token types shared across undo submodules.
use super::{list, ItemIdentity, Journal, Step};

// The codec bounds an op name, so a barrier truncates an over-long one to fit it.
const MAX_OP_LEN: usize = 128;

// The codec refuses an over-long op, so the marker carries the fitting prefix.
pub(super) fn placeholder_op(op: &str) -> String {
    let short: String = op.chars().take(MAX_OP_LEN).collect();
    if short.is_empty() {
        "operation".to_string()
    } else {
        short
    }
}

// A barrier is one payload-free step and nothing else, so a mixed entry never matches.
pub(super) fn is_barrier(entry: &Entry) -> bool {
    matches!(&entry.steps[..], [Step::Barrier])
}

// One user-visible operation, however many steps it took, named the way the status bar already named it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub op: String,
    pub steps: Vec<Step>,
}

impl Entry {
    pub(crate) fn rebase(&mut self, old: &ItemIdentity, new: &ItemIdentity) {
        self.rebase_with(&mut |identity| {
            if identity.unchanged_for_move(old) {
                *identity = new.clone();
            }
        });
    }

    pub(crate) fn rebase_with(&mut self, change: &mut impl FnMut(&mut ItemIdentity)) {
        for step in &mut self.steps {
            crate::backend::undorebase::rebase_step(step, change);
        }
    }
}

// What one journal entry's steps touched, with tag-only changes tracked separately.
#[derive(Default)]
pub(crate) struct Reached {
    pub dirs: Vec<std::path::PathBuf>,
    pub tags: Vec<std::path::PathBuf>,
    // What a finished redo could not clean up, said beside its success; empty when there is nothing to say.
    pub left: String,
    // The lists a finished redo made, which its history entry names by now.
    pub(crate) lists: Vec<u64>,
}

impl Reached {
    pub(crate) fn of(steps: &[Step]) -> Reached {
        let tags = steps
            .iter()
            .filter_map(|step| {
                if let Step::Tags { path, .. } = step {
                    Some(path.clone())
                } else {
                    None
                }
            })
            .collect();
        Reached {
            dirs: Journal::touched_paths(steps),
            tags,
            left: String::new(),
            lists: list::nonces(steps),
        }
    }
}

pub(crate) struct UndoToken {
    pub(crate) generation: Option<u64>,
    pub(crate) entry: Entry,
    pub(super) revision: u64,
}
