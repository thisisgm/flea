//! Back and Up return a row to the screen line it held when its folder was left.
use super::{
    history::{join, leaf_of, trim_slash, Entry, History},
    Navigator, Refusal,
};
use crate::{
    columns::geometry::active_content,
    list::Metrics,
    pane::{Kind, Pane},
    state::Shell,
    window::{pane::PaneHost, startup::View},
};
use gpui::Window;

/// A landed row and how far below the viewport's top it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    pub listing: usize,
    pub cursor: usize,
    pub offset: f32,
    /// A return shows its row whole; a re-read leaves a row the user scrolled away where it was.
    pub whole: bool,
}

impl Landing {
    /// The offset for a viewport and row height, which may both have changed since the row was left.
    pub fn offset_in(&self, height: f32, row: f32) -> f32 {
        if self.whole {
            self.offset.clamp(0., (height - row).max(0.))
        } else {
            self.offset
        }
    }
}

impl History {
    // The line the folder's latest visit left this child on; a visit left from another row names none.
    fn line_of(&self, folder: &str, child: &str) -> Option<f32> {
        self.back
            .iter()
            .chain(&self.forward)
            .filter(|entry| !entry.stale && trim_slash(&entry.path) == trim_slash(folder))
            .find(|entry| join(&entry.path, &entry.name) == trim_slash(child))
            .and_then(|entry| entry.line)
    }
}

/// An Up whose listing has not landed: the row it selects there and the line that row was left on.
#[derive(Debug)]
pub(super) struct Climb {
    folder: String,
    child: String,
    line: Option<f32>,
    // The pane's commit count when this Up was asked for; its own listing's commit moves it on.
    commits: usize,
}

impl Climb {
    pub fn entry(&self) -> Entry {
        Entry {
            line: self.line,
            ..Entry::new(self.folder.as_str(), leaf_of(&self.child), 0)
        }
    }

    pub fn is_for(&self, folder: &str) -> bool {
        self.folder == folder
    }

    /// Still out for this place; a landed Up locating its row owes a re-read of the same folder nothing.
    pub fn is_out(&self, pane: &Pane) -> bool {
        self.is_for(pane.place()) && self.commits == pane.swap.counters.commits
    }
}

fn draws_rows(pane: &Pane) -> bool {
    matches!(pane.state.kind, Kind::Ready | Kind::Empty)
}

impl Navigator {
    // The place a step leaves; a listing still out was never stood in, so only the drawn folder is departed.
    pub(super) fn capture(&mut self, pane: &Pane) -> Entry {
        let (entry, stood) = self.leaving(pane);
        if stood {
            self.history.leave(&entry.path);
        }
        entry
    }

    /// The place a step would leave and whether the pane stood in it, with no visit marked: a swap may still be undone.
    pub(crate) fn leaving(&self, pane: &Pane) -> (Entry, bool) {
        match self.pending_entry(pane) {
            Some(owed) => (owed, false),
            None => {
                let cleared = self.cleared_visit(pane).cloned();
                (cleared.unwrap_or_else(|| self.drawn(pane)), true)
            }
        }
    }

    /// Whether the folder the listing out asked for is the one being visited. The last folder listed cannot tell: a step
    /// that was refused or never answered left it, and only rows on screen begin a new visit.
    pub(super) fn stands(&self, pane: &Pane) -> bool {
        let drawn = pane.busy() && pane.place() == pane.path() && draws_rows(pane);
        drawn || self.cleared_visit(pane).is_some()
    }

    // The visit a slow reload still stands in after its wait cleared the rows.
    fn cleared_visit(&self, pane: &Pane) -> Option<&Entry> {
        self.visit
            .as_ref()
            .filter(|visit| pane.busy() && !draws_rows(pane) && visit.path == pane.place())
    }

    /// The visit a listing of `path` reloads: none when the pane has left that folder or draws no rows of it.
    pub(super) fn reloaded_visit(&self, pane: &Pane, path: &str) -> Option<Entry> {
        (!pane.busy() && path == pane.path() && draws_rows(pane)).then(|| self.drawn(pane))
    }

    pub(super) fn climb(
        &mut self,
        pane: &mut Pane,
        child: String,
        folder: String,
    ) -> Result<bool, Refusal> {
        // Up past the root asks for the listing already out, which keeps the row it owes.
        if pane.busy() && pane.place() == folder {
            return Ok(false);
        }
        let line = self.history.line_of(&folder, &child);
        self.pending_select = Some(child.clone());
        let opened = self.open(pane, &folder);
        self.climb = Some(Climb {
            folder,
            child,
            line,
            commits: pane.swap.counters.commits,
        });
        opened
    }

    // A listing of another folder supersedes the Up still out, and takes the row it would have selected.
    pub(super) fn retire_climb(&mut self, path: &str) {
        if self.climb.as_ref().is_some_and(|climb| !climb.is_for(path)) {
            self.end_climb();
        }
    }

    // The Up's own row goes with it, while a search's or a refresh's selection stays armed.
    fn end_climb(&mut self) {
        if let Some(climb) = self.climb.take()
            && self.pending_select.as_ref() == Some(&climb.child)
        {
            self.pending_select = None;
            self.select_locate = None;
        }
    }

    /// The user's own scroll takes over from a returned row still waiting for its view or its window.
    pub(crate) fn user_scrolled(&mut self) {
        self.landing = None;
        self.grid_landing = None;
        self.end_climb();
    }

    pub(super) fn drop_select(&mut self) {
        self.creation_select = None;
        self.pending_select = None;
        self.select_locate = None;
        self.climb = None;
    }

    pub(super) fn climb_line(&self, target: &str) -> Option<f32> {
        let climb = self.climb.as_ref()?;
        climb.line.filter(|_| climb.child == target)
    }

    pub(super) fn owe_line(&mut self, pane: &Pane, line: Option<f32>) {
        self.landing = line.map(|offset| Landing {
            listing: pane.held.listing,
            cursor: pane.cursor,
            offset,
            whole: true,
        });
    }
}

impl PaneHost {
    /// How far below the viewport's top the cursor's row stands in the drawn view, none while a filter hides it.
    pub(crate) fn cursor_line(&self) -> Option<f32> {
        let cursor = self.pane.cursor;
        // A step before the returned row is drawn leaves it on the line it is still owed.
        if let Some(owed) = self
            .owed(self.nav.landing)
            .or(self.owed(self.nav.grid_landing))
        {
            return Some(owed.offset);
        }
        self.row_shown(cursor).then(|| match &self.nav.viewport {
            Some(grid) => grid.offset(cursor),
            None => {
                self.input.view_index(cursor) as f32 * self.pane.row_height() - self.painted_y()
            }
        })
    }

    // A newer listing or a moved cursor ends what a landing owed.
    fn owed(&self, landing: Option<Landing>) -> Option<Landing> {
        let here = (self.pane.held.listing, self.pane.cursor);
        landing.filter(|landing| (landing.listing, landing.cursor) == here)
    }

    // Puts a returned row on its line inside the scroll bounds of the viewport the pane has now.
    fn put_on_line(&mut self, landing: Landing, view: View) {
        let row = self.pane.row_height();
        let total = self.filter.shown_total(self.pane.held.total);
        let face = &self.list.borrow().typeface;
        // The commit dropped the extent, and without the space under the last row a list left at its end lands short.
        self.pane.scroll_extent = Some(if view == View::Columns {
            active_content(Default::default(), total, row, face)
        } else {
            total as f32 * row + Metrics::for_typeface(face).header
        });
        let top = self.input.view_index(landing.cursor) as f32 * row;
        self.pane
            .scroll_to(top - landing.offset_in(self.pane.viewport_height(), row));
        self.pane.requests.initial_first = Some((self.pane.scroll_y / row).floor() as usize);
    }

    /// The first frame of the settled view repeats a landing whose view was still arriving: the frames between
    /// drew another viewport and clamped the scroll to it.
    pub(crate) fn settle_line(&mut self, view: View) {
        if self.staged_view().is_some() {
            return;
        }
        let owed = self.nav.landing.take();
        // Grid takes its own landing with its tile layout.
        if view != View::Grid
            && let Some(landing) = self.owed(owed)
        {
            self.put_on_line(landing, view);
        }
    }
}

impl Shell {
    /// Puts a returned row on its line in the view its folder is about to be drawn in, not the one just left.
    pub(crate) fn land_line(&mut self, side: usize, window: &Window) {
        self.sync_sequence_after_listing(side);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.nav.landing = host.owed(host.nav.landing);
        let Some(landing) = host.nav.landing else {
            return;
        };
        let view = self.landing_view(side);
        let height = (view != self.view).then(|| self.grid_destination_heights(view, window).0);
        let arriving = height.is_some() || self.shown_view() != self.view;
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if let Some(height) = height {
            host.pane.set_height(height);
        }
        host.put_on_line(landing, view);
        host.nav.grid_landing = (view == View::Grid).then_some(landing);
        if !arriving {
            host.nav.landing = None;
        }
    }

    // The folder's own view, else the one a staged switch is waiting to draw.
    fn landing_view(&self, side: usize) -> View {
        if side != self.focus_side {
            return self.view;
        }
        self.arriving_view()
            .or_else(|| self.panes[side].as_ref()?.staged_view())
            .unwrap_or(self.view)
    }
}

#[cfg(test)]
#[path = "line_tests.rs"]
mod tests;
