//! One burst of foreign writes is one re-read, held while an interaction owns the rows.

// The deadline absorbs later notifications instead of restarting, so continuous change still settles.
pub const WATCH_MS: u64 = 400;
const NAVIGATION_MS: u64 = 600;

// The states that own the rows; a re-read renumbers every row, so it waits while any is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    pub pointer_held: bool,
    pub dragging: bool,
    pub menu_open: bool,
    pub menu_pending: bool,
    pub editing: bool,
    pub rename_pending: bool,
    pub filter_typing: bool,
    pub search: bool,
    pub selection_band: bool,
    pub collision_pending: bool,
    pub paths_pending: bool,
    pub paths_orphans: usize,
    pub clip_pending: bool,
    pub(crate) navigation_until: u64,
}

impl Gate {
    pub(crate) fn navigating(&mut self, now: u64) {
        self.navigation_until = now.saturating_add(NAVIGATION_MS);
    }

    pub fn owned(&self) -> bool {
        self.blocks_listing_activation() || self.filter_typing || self.search
    }

    // Search and filter keep background re-reads waiting while visible rows remain clickable.
    pub fn blocks_listing_activation(&self) -> bool {
        self.pointer_held
            || self.dragging
            || self.menu_open
            || self.menu_pending
            || self.editing
            || self.rename_pending
            || self.selection_band
            || self.collision_pending
            || self.paths_pending
            || self.clip_pending
    }
}

#[derive(Default, Debug)]
pub struct Watch {
    pub stale: bool,
    pub due: Option<u64>,
    pub notices: usize,
    pub rereads: usize,
    owed: bool,
    // Something outside the window reads it, so its debt is paid although nobody sees it.
    wanted: bool,
    // Earliest time an outside IPC reader on a hidden window may trigger another watched re-list.
    ipc_floor: u64,
    pace: flea::relistpace::Pace,
}

impl Watch {
    // Unsolicited; a notice for a directory the pane has left says nothing about this one.
    pub fn changed(&mut self, path: &str, drawn: &str, now: u64) -> bool {
        if path != drawn {
            return false;
        }
        self.notices += 1;
        self.stale = true;
        if self.due.is_none() {
            self.due = Some(self.pace.after(now.saturating_add(WATCH_MS)));
        }
        true
    }

    // The pane's own finished write: the re-read is owed now, and it pays any notice still waiting with it.
    pub fn owe(&mut self, now: u64) {
        self.stale = true;
        self.due = Some(now);
        self.owed = true;
    }

    /// A listing landed or failed: a notice that came meanwhile waits out the rest its re-read earned.
    pub(crate) fn landed(&mut self, now: u64) {
        if self.pace.landed(now) {
            self.ipc_floor = self.pace.after(now.saturating_add(WATCH_MS));
        }
        if !self.owed {
            self.due = self.due.map(|due| {
                let floor = if self.wanted { self.ipc_floor } else { 0 };
                self.pace.after(due.max(floor))
            });
        }
    }

    /// Nobody sees the rows: the debt stays and its timer goes, unless this pane's own write or a reader outside asks.
    pub(crate) fn rest_unseen(&mut self) -> bool {
        let rests = !self.owed && !self.wanted;
        if rests {
            self.due = None;
        }
        rests
    }

    /// The window is seen again, or something outside reads it: a debt left resting is due.
    pub(crate) fn seen(&mut self, now: u64, wanted: bool) {
        if self.stale {
            self.wanted = wanted;
            if self.due.is_none() {
                self.due = Some(self.pace.after(now));
            }
        }
    }

    /// An outside IPC reader on a hidden window wants stale rows flushed once any rest floor has elapsed.
    pub(crate) fn seen_now(&mut self, now: u64) {
        if self.stale {
            self.wanted = true;
            let earliest = self.pace.after(self.ipc_floor);
            self.due = Some(now.max(earliest));
        }
    }

    /// The re-read owed is this pane's own finished write.
    pub(crate) fn own_write(&self) -> bool {
        self.owed
    }

    // True when the owed re-read is due and nothing holds the rows; a held debt is kept, not dropped.
    pub fn fire(&mut self, now: u64, busy: bool, navigation_until: u64) -> bool {
        if !self.owed
            && !self.wanted
            && now < navigation_until
            && self.due.is_some_and(|due| now >= due)
        {
            self.due = Some(navigation_until);
            return false;
        }
        match self.due {
            Some(due) if now >= due => {
                self.due = None;
                if !self.stale || busy {
                    return false;
                }
                self.stale = false;
                self.wanted = false;
                if !std::mem::take(&mut self.owed) {
                    self.pace.asked(now);
                }
                self.rereads += 1;
                true
            }
            _ => false,
        }
    }

    // Busy going false pays a held debt through the same deadline.
    pub fn settle(&mut self, now: u64, busy: bool) {
        if self.stale && !busy && self.due.is_none() {
            self.due = Some(if self.owed {
                now
            } else {
                self.pace.after(now.saturating_add(WATCH_MS))
            });
        }
    }

    pub fn wait(&self, now: u64) -> Option<u64> {
        self.due.map(|due| due.saturating_sub(now))
    }

    // A debt owed by the directory the pane left is not owed by the one it arrived in.
    pub fn clear(&mut self) {
        self.stale = false;
        self.due = None;
        self.owed = false;
        self.wanted = false;
    }

    /// Another folder opened: neither the debt nor the rest is its own.
    pub(crate) fn left(&mut self) {
        self.clear();
        self.ipc_floor = 0;
        self.pace = Default::default();
    }
}

// inotify hears nothing a FUSE mount or a network share changes on its far side, so only those folders re-read when the window returns.
pub fn blind(fs: &str, class: &str) -> bool {
    fs == "fuse" || matches!(class, "network" | "phone")
}

// The window's activation as a latch: only a return after leaving owes a re-read, never the first activation or a repeat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Front {
    #[default]
    Unseen,
    Shown,
    Left,
}

impl Front {
    pub fn turn(&mut self, active: bool) -> bool {
        let returned = active && *self == Front::Left;
        *self = match (active, *self) {
            (true, _) => Front::Shown,
            (false, Front::Unseen) => Front::Unseen,
            (false, _) => Front::Left,
        };
        returned
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
