//! The cuts a finished paste used up. A clear runs on the backend's own time and may only signal the owner, so a read or a slower watcher can still name one long after.
use super::{Clip, EntryHandle, Out, Session};
use crate::ui_logic_file_clipboard::wire::clip_clear_line;
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};

// Each spend leaves every report and read before it in doubt, so an older cut has no way back.
const KEPT: usize = 16;

// What its clear matches: the token, or the files where none was known, kept as a hash since a cut may name very many. Two that hash alike cost one read.
#[derive(PartialEq)]
enum Cut {
    Token(String),
    // The files, and the newest publish there was: a later one of the same files is a cut of its own.
    Files(u64, u64),
}

#[derive(Default)]
pub(super) struct Spends(VecDeque<Cut>);

impl Spends {
    fn files(paths: &[String]) -> u64 {
        let mut hasher = DefaultHasher::new();
        paths.hash(&mut hasher);
        hasher.finish()
    }

    fn add(&mut self, cut: Cut) {
        self.0.retain(|held| *held != cut);
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back(cut);
    }

    // Whether a clear already sent takes this selection off the clipboard; `order` is the publish it is, zero for another owner's.
    fn hold(&self, clip: &Clip, order: u64) -> bool {
        let by_files = |cut: &Cut| matches!(cut, Cut::Files(..));
        let files = (clip.moving && self.0.iter().any(by_files)).then(|| Self::files(&clip.paths));
        clip.moving
            && self.0.iter().any(|cut| match cut {
                Cut::Token(token) => *token == clip.token,
                Cut::Files(held, newest) => Some(*held) == files && order <= *newest,
            })
    }
}

impl Session {
    // Every capture shares its entry's eventual token; only a matching entry can empty the current selection.
    pub fn spent(&mut self, captured: &Clip, entry: &EntryHandle, spends_cut: bool) -> Vec<Out> {
        if !(spends_cut && captured.moving) {
            return Vec::new();
        }
        let token = match entry.token() {
            "" => captured.token.as_str(),
            token => token,
        };
        let (cut, line) = if token.is_empty() {
            let files = Cut::Files(Spends::files(&captured.paths), self.generation);
            (files, clip_clear_line("", &captured.paths))
        } else {
            (Cut::Token(token.to_owned()), clip_clear_line(token, &[]))
        };
        self.spends.add(cut);
        if self.current_entry == *entry {
            self.empty();
        } else if self.spends.hold(&self.current, 0) {
            // Another entry of the same cut, which the clear takes too.
            self.unsettle();
        }
        vec![Out::Send(line)]
    }

    /// Whether the current selection is a cut already spent; the entry a spend takes is never current again, so an unanswered or refused copy is not.
    pub(super) fn holds_spent(&self) -> bool {
        let order = self.owned.order(&self.current.token).unwrap_or(0);
        !self.publishing() && !self.held_alone() && self.spends.hold(&self.current, order)
    }

    /// A paste waits for a read, and fires a spent cut only where that very read names it.
    pub(super) fn drop_spent(&mut self, read: Option<&Clip>) {
        if self.holds_spent() && read != Some(self.current()) {
            self.empty();
        }
    }

    // The watchers and any read still out have yet to name the clipboard this leaves.
    fn empty(&mut self) {
        self.current = Default::default();
        self.current_entry = EntryHandle::default();
        self.revision += 1;
        self.unsettle();
    }
}
