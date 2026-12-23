//! The model's finished pastes: each spends the cut it captured, whose clear still waits its turn, and no press moves that cut again unread.
use super::super::EntryHandle;
use super::{Clip, World, Write};

// One selection in the history: a token names it for good, and only its place tells one without from another of the same files.
pub(super) type Name = (String, Option<usize>);

// A paste still under way, with the cut it captured.
pub(super) struct Moving {
    side: usize,
    cut: Clip,
    entry: EntryHandle,
    name: Name,
}

impl World {
    // What a paste fires now is no cut an earlier one used up.
    pub(super) fn unspent(&self) {
        let name = self.name(self.session.current());
        assert!(
            !self.spent.contains(&name),
            "moves the spent {name:?}: {:#?}",
            self.log
        );
    }

    fn name(&self, clip: &Clip) -> Name {
        let newest = self.copies.len().checked_sub(1);
        match newest.filter(|_| clip.token.is_empty()) {
            // This window's own copy, before its answer.
            Some(newest) if self.copies[newest].clip == *clip => (format!("own-{newest}"), None),
            // The newest such offer the window was told of, not one it has yet to hear about.
            _ if clip.token.is_empty() => {
                let told = &self.history[..=self.told];
                (String::new(), told.iter().rposition(|held| held == clip))
            }
            _ => (clip.token.clone(), None),
        }
    }

    // A paste takes the selection it fires with, and spends a cut only once it is done.
    pub(super) fn paste(&mut self, side: usize) {
        let cut = self.session.current().clone();
        if cut.moving {
            self.moves.push(Moving {
                side,
                name: self.name(&cut),
                entry: self.session.capture(),
                cut,
            });
        }
    }

    pub(super) fn finish(&mut self) {
        if self.moves.is_empty() {
            return;
        }
        let at = self.roll(self.moves.len());
        let Moving {
            side,
            mut cut,
            entry,
            name,
        } = self.moves.remove(at);
        self.log.push(format!("{side} spends {name:?}"));
        self.session.spent(&cut, &entry, true);
        // A finished move is as good as a report of the cut it took.
        let place = name.1.or_else(|| {
            let named = |held: &Clip| held.token == name.0;
            self.history.iter().rposition(named)
        });
        self.told = self.told.max(place.unwrap_or(0));
        self.spent.push(name);
        if !entry.token().is_empty() {
            cut.token = entry.token().to_owned();
        }
        self.sides[side].writes.push_back(Write::Clear(cut));
    }
}
