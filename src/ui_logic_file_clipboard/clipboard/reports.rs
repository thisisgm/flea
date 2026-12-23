//! Each watcher keeps one slot, its newest report, so what they say is compared and never queued. A selection is known only while they agree on it; anything else waits for a read.
use super::{Beside, Clip, EntryHandle, GetWait, Session, SetEntry, HOST};
use std::sync::Arc;

// The slot of a refused read, which is no watcher's.
const READER: u64 = HOST - 1;

/// The last selection one watcher named.
pub(super) struct View {
    backend: u64,
    clip: Arc<Clip>,
    beside: Beside,
    // This watcher has named the publish that is the anchor, or something past it, so its next report is newer still. A read proves no such thing: the same files may be offered twice.
    caught_up: bool,
    // It has named another owner's selection since the anchor.
    foreign: bool,
    // The last read asked before this report; that read may be the older of the two.
    asked: u64,
}

impl View {
    fn names(&self, clip: &Clip, beside: Beside) -> bool {
        self.beside == beside && *self.clip == *clip
    }
}

impl Session {
    /// Whether every watcher that reported since the anchor names the current selection, with no publish left that could replace it.
    pub(super) fn settled(&self) -> bool {
        let mut views = self.views.iter();
        let past = !self.views.is_empty() && self.views.iter().all(|view| view.caught_up);
        self.sets.is_empty()
            && (past || !self.displaced)
            && views.all(|view| view.names(&self.current, self.beside))
    }

    /// Whether this window's own copy is still the anchor, and every report since is that copy or a slower watcher's older publish. The names are ranked afresh: an answer may prove one another owner's.
    pub(super) fn unrivalled(&self) -> bool {
        let own = |view: &View| {
            self.rank(&view.clip)
                .is_some_and(|rank| rank == self.published || !view.caught_up)
        };
        self.published != 0 && self.views.iter().all(|view| !view.foreign && own(view))
    }

    // Which publish of this window a clip names: by its token once answered, by its files and intent before.
    fn rank(&self, clip: &Clip) -> Option<u64> {
        if clip.token.is_empty() {
            return None;
        }
        self.owned.order(&clip.token).or_else(|| {
            self.sets
                .iter()
                .filter(|set| set.clip.moving == clip.moving && set.clip.paths == clip.paths)
                .map(|set| set.order)
                .max()
        })
    }

    // Whether anything this slot named may have been another owner's; a guess it moves on from is never checked again, so it counts.
    fn strayed(&self, view: &View) -> bool {
        view.foreign || self.owned.order(&view.clip.token).is_none()
    }

    // Whether a watcher that names this clip has caught up with the anchor, itself or beside one that has. One empty offer or text looks like any other, so only files prove it.
    fn reaches(&self, clip: &Clip) -> bool {
        let beside = |view: &View| view.caught_up && *view.clip == *clip;
        self.anchor.is_none()
            || (self.published != 0 && self.rank(clip) == Some(self.published))
            || (!clip.is_empty() && self.views.iter().any(beside))
    }

    /// Takes one watcher's report into its slot. A watch that was down until now proves nothing newer: its line may have been queued before the last read.
    pub(super) fn report(&mut self, backend: u64, clip: &str, paths: Vec<String>, token: String) {
        let beside = Beside::read(clip);
        let mut clip = Arc::new(Self::replace(clip, paths, token));
        if clip == self.current {
            clip = Arc::clone(&self.current);
        }
        let slot = self.views.iter().position(|view| view.backend == backend);
        let before = slot.map(|at| self.views.remove(at));
        let leads = before.as_ref().is_some_and(|view| {
            view.names(&self.current, self.beside)
                || (self.publishing() && self.rank(&view.clip) == Some(self.published))
        });
        let strayed = before.as_ref().is_some_and(|view| self.strayed(view));
        let foreign = strayed || self.rank(&clip).is_none();
        let caught_up = before.is_some_and(|view| view.caught_up) || self.reaches(&clip);
        // A repeat with no token may be another image or another owner's files, so it is shown again.
        let again = clip.token.is_empty();
        self.views.push(View {
            backend,
            clip,
            beside,
            caught_up,
            foreign,
            asked: self.get_sequence,
        });
        self.follow(leads, again);
    }

    /// Shows what the newest report names where its watcher `leads`, having named the current selection before, or every live watcher agrees.
    pub(super) fn follow(&mut self, leads: bool, again: bool) {
        let mut live = self
            .views
            .iter()
            .rev()
            .filter(|view| view.backend != READER && !self.failed.contains(&view.backend));
        let Some(view) = live.next() else {
            return;
        };
        let agreed = leads || live.all(|other| other.names(&view.clip, view.beside));
        let same = view.names(&self.current, self.beside);
        if !agreed || (same && !again) || self.stale(view) {
            return;
        }
        let (clip, beside) = (Arc::clone(&view.clip), view.beside);
        // A slower watcher's word never outranks a read already asked for.
        self.generation += u64::from(view.caught_up);
        self.displaced |= !same;
        self.show(clip, beside);
    }

    // An own publish named again, or behind a newer one by a watcher that has not caught up, changes nothing.
    fn stale(&self, view: &View) -> bool {
        self.rank(&view.clip)
            .is_some_and(|rank| rank == self.held || (rank < self.held && !view.caught_up))
    }

    /// A publish was answered, with an empty token where it was refused.
    pub(super) fn answered(&mut self, set: &SetEntry, token: &str) {
        for get in self.gets.iter_mut().filter(|_| !token.is_empty()) {
            if get.backend == set.backend {
                get.passed = token.to_owned();
            } else {
                get.crossed = true;
            }
        }
        // Only another publish of the same backend is known to come after this one; a read is not, unless it named it.
        let ordered = self.published != 0 && self.anchor == Some(set.backend);
        if set.order == self.published {
            for view in &mut self.views {
                view.caught_up = !token.is_empty() && view.clip.token == token;
            }
            self.follow(false, false);
        } else if !token.is_empty() && !ordered && self.current.token != token {
            // It may have reached the clipboard after the anchor did.
            self.unsettle();
        }
    }

    // Two sources disagree in no known order, so no report settles it and only a read asked from here on or another copy can.
    pub(super) fn unsettle(&mut self) {
        self.gets.iter_mut().for_each(|get| get.crossed = true);
        self.anchor = Some(HOST);
        self.published = 0;
        self.displaced = true;
        self.views
            .iter_mut()
            .for_each(|view| view.caught_up = false);
    }

    /// Takes a read as the new anchor, unless a copy, a later read or a watcher past the anchor came since it was asked. Only reports from that time still count against it.
    pub(super) fn read(&mut self, waiting: &GetWait, clip: Arc<Clip>, beside: Beside) {
        // Two backends work in no known order, so an answer from one leaves the other's in doubt.
        for get in &mut self.gets {
            get.crossed |= get.backend != waiting.backend;
        }
        let same = self.beside == beside && self.current == clip;
        let before = waiting.sequence <= self.settled_get_sequence;
        if before || (waiting.generation != self.generation && !same) {
            // An older publish of this window is history; anything else may have come after the anchor, as no read waits for a write.
            let order = self.owned.order(&clip.token);
            if !(before && order.is_some_and(|order| order < self.published)) {
                self.refuse(clip, beside);
            }
            return;
        }
        self.settled_get_sequence = waiting.sequence;
        self.views.retain_mut(|view| {
            view.caught_up = false;
            view.asked >= waiting.sequence
        });
        self.anchor = Some(waiting.backend);
        self.published = 0;
        self.displaced = false;
        let crossed =
            waiting.crossed || !(waiting.passed.is_empty() || waiting.passed == clip.token);
        if !same || clip.token.is_empty() {
            self.show(clip, beside);
        }
        if crossed {
            self.unsettle();
        }
    }

    // A refused read still saw this selection, so it stands against the current one until the next read or copy.
    fn refuse(&mut self, clip: Arc<Clip>, beside: Beside) {
        let slot = self.views.iter().position(|view| view.backend == READER);
        let before = slot.map(|at| self.views.remove(at));
        let strayed = before.is_some_and(|view| self.strayed(&view));
        self.views.push(View {
            backend: READER,
            foreign: strayed || self.rank(&clip).is_none(),
            clip,
            beside,
            caught_up: false,
            asked: self.get_sequence,
        });
    }

    fn show(&mut self, clip: Arc<Clip>, beside: Beside) {
        self.revision += 1;
        self.current_entry = EntryHandle::new(&clip.token);
        self.held = self.rank(&clip).unwrap_or(0);
        self.current = clip;
        self.beside = beside;
    }
}
