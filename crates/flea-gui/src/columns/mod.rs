//! The Columns view: one track per drawn column over the pane's listing and its peeked neighbours, the third hosting the cursor row.
pub mod cache;
pub mod carry;
mod cells;
pub mod edge;
pub mod element;
mod focus_paint;
pub mod geometry;
mod glyphs;
pub mod landing;
pub mod menu;
pub mod paint;
mod peek_flow;
pub mod peeks;
pub mod preview_host;
mod resize;
pub mod sets;
mod timing;
mod tracks;
pub(crate) mod walks;

/// The listing window and face the active track reads, re-exported read-only for the shell and the unit tests.
pub use crate::list::{pane::Held, Typeface};
use crate::navigation::history::join;
/// The elision every track's names take, for a reader that checks a drawn name.
pub use crate::row::middle_elide;
use carry::Plan;
use flea::protocol::RowFacts;
use geometry::{keep_asks, neighbour_asks, Layout};
use landing::Landing;
use peeks::{Lens, Peeks};
use preview_host::{
    swap_key, Cursor, Host, Moment, Move, PreviewProducer, PreviewSettings, ThirdSwap,
};
use std::rc::Rc;
pub use tracks::{TrackRows, TrackState, TrackView};

/// The pane facts a Columns event reads, a snapshot the shell builds from the committed pane.
#[derive(Clone, Copy)]
pub struct PaneView<'a> {
    pub lens: Lens<'a>,
    /// Search.baseOf: a search's base, else the listing's own path.
    pub base: &'a str,
    /// The cursor's row while the filter shows it, else None.
    pub cursor_row: Option<&'a RowFacts>,
    pub window_miss: bool,
    pub cursor: usize,
    /// The held window's listing generation, so rows landing under an unmoved cursor still follow it.
    pub listing: usize,
    pub in_flight: bool,
    /// The filter hid the cursor row with rows still shown.
    pub filter_hid_cursor: bool,
}

impl PaneView<'_> {
    pub(crate) fn child(&self) -> String {
        self.cursor_row
            .filter(|row| row.dir)
            .map(|row| join(self.base, &row.name))
            .unwrap_or_default()
    }
}

/// The two producers the third column hosts, owned by G2 previews.
pub struct Ports<'a> {
    pub swap: &'a mut dyn ThirdSwap,
    pub preview: &'a mut dyn PreviewProducer,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    visible: bool,
    count: usize,
    order: (bool, bool),
    child: String,
    cursor: (usize, usize),
    window_miss: bool,
    shown_child: String,
}

/// ColumnsArea: the peek store, the landing, the third column's host and the drawn keep set, driven by pane events.
pub struct Area {
    pub layout: Layout,
    pub visible: bool,
    pub limit: Option<f64>,
    pub share: f64,
    pub settings: PreviewSettings,
    pub peeks: Peeks,
    pub landing: Landing,
    pub host: Host,
    pub carry: Option<Plan>,
    /// keep.drawn: every column directory drawn at the last refresh, which each watching peek names.
    pub drawn: Vec<String>,
    pub outbox: Vec<String>,
    pub stored: Vec<u32>,
    /// preview.tracks as weights, empty for equal columns left of the third.
    pub weights: Vec<f32>,
    pub stored_tracks: Option<Vec<u32>>,
    pub peek_requests: usize,
    pub(crate) folder_mtimes: bool,
    pub(crate) defer_cursor: bool,
    /// The child path whose empty reply landed settled, so its hero skips the entrance.
    pub hero_settled: Option<String>,
    /// Qt.callLater's settle: the time it was deferred, due at once on the next tick.
    settle_later: Option<u64>,
    seen: Seen,
    tracks: tracks::Tracks,
}

impl Area {
    pub fn new(
        width: f32,
        height: f32,
        limit: Option<f64>,
        share: f64,
        settings: PreviewSettings,
    ) -> Self {
        Self {
            layout: Layout::new(width, limit, share, None),
            visible: true,
            limit,
            share,
            settings,
            peeks: Peeks::default(),
            landing: Landing::default(),
            host: Host::default(),
            carry: None,
            drawn: Vec::new(),
            outbox: Vec::new(),
            stored: Vec::new(),
            weights: Vec::new(),
            stored_tracks: None,
            peek_requests: 0,
            folder_mtimes: false,
            defer_cursor: false,
            hero_settled: None,
            settle_later: None,
            seen: Seen::default(),
            tracks: tracks::Tracks::new(height),
        }
    }

    pub fn count(&self) -> usize {
        self.layout.count
    }

    /// The drawn tracks as of the last event, which the Elements paint without rebuilding.
    pub fn tracks(&self) -> &Rc<[TrackView]> {
        self.tracks.views()
    }

    pub fn tracks_built(&self) -> usize {
        self.tracks.views().len()
    }

    pub fn tracks_constructed(&self) -> usize {
        self.tracks.constructed
    }

    #[cfg(test)]
    pub(crate) fn tracks_rebuilt(&self) -> usize {
        self.tracks.rebuilt
    }

    pub fn tracks_dropped(&self) -> usize {
        self.tracks.dropped
    }

    fn relayout(&mut self) {
        let drag = self.host.edge.last;
        let weights = self.host.edge.widths.as_deref().unwrap_or(&self.weights);
        self.layout = Layout::weighted(self.layout.width, self.limit, self.share, drag, weights);
        self.tracks.place(&self.layout);
    }

    /// A resize re-lays every track in the same pass, with no re-read; a changed count draws at the next sync, which asks the new set.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.layout.width = width;
        self.tracks.height = height;
        self.relayout();
    }

    pub fn set_limit(&mut self, limit: Option<f64>) {
        self.limit = limit;
        self.relayout();
    }

    fn cursor<'a>(pane: &PaneView<'_>, child: &'a str) -> Cursor<'a> {
        Cursor {
            row: pane.cursor_row.is_some(),
            is_dir: pane.cursor_row.is_some_and(|row| row.dir),
            child,
        }
    }

    fn answered(&self, lens: &Lens<'_>, path: &str) -> bool {
        self.peeks.answered(&lens.key(path), path)
    }

    /// refreshNeighbours: a hidden view asks nothing, nor a carried navigation before its rows land.
    pub fn refresh(&mut self, pane: &PaneView<'_>, ports: &mut Ports<'_>) {
        if !self.visible || self.carry.is_some() && pane.in_flight {
            return;
        }
        let lens = pane.lens;
        let asks = neighbour_asks(lens.here, self.layout.width, self.limit);
        let shown = &self.host.shown;
        let child = if self.defer_cursor {
            shown.child.clone()
        } else {
            pane.child()
        };
        let plan = keep_asks(&mut self.drawn, &asks, &child);
        if shown.is_dir && !shown.child.is_empty() && !self.drawn.contains(&shown.child) {
            self.drawn.push(shown.child.clone());
        }
        for (path, again) in plan {
            self.ask(&lens, &path, again, again);
        }
        ports.preview.follow_selection();
    }

    /// moveThird for the cursor as the pane holds it now.
    pub fn move_third(
        &mut self,
        pane: &PaneView<'_>,
        ports: &mut Ports<'_>,
        settled: bool,
        now: u64,
    ) -> Move {
        let child = pane.child();
        let moment = Moment {
            carried_gap: self.carry.is_some() && pane.in_flight && pane.cursor_row.is_none(),
            window_miss: pane.window_miss,
            filter_hid_cursor: pane.filter_hid_cursor,
            settled,
            answered_child: self.answered(&pane.lens, &child),
            file_row: pane.cursor_row.is_some_and(|row| !row.dir),
        };
        let key = swap_key(pane.lens.here, pane.cursor);
        let moved = self.host.move_third(
            Self::cursor(pane, &child),
            moment,
            self.settings,
            ports,
            &key,
            now,
        );
        self.settle_later = (moved == Move::SettleLater).then_some(now);
        moved
    }

    /// The one entry after any pane change: each derived value that moved runs its ColumnsArea handler, in order.
    pub fn sync(&mut self, pane: &PaneView<'_>, ports: &mut Ports<'_>, now: u64) {
        if self.defer_cursor && self.visible {
            self.rebuild(pane);
            return;
        }
        if self.settle_later.take().is_some() && pane.filter_hid_cursor {
            self.move_third(pane, ports, true, now);
        }
        let child = pane.child();
        // A settled entrance lasts its own landing: the hero entrance runs again once the child leaves.
        if !pane.window_miss && self.hero_settled.as_deref() != Some(child.as_str()) {
            self.hero_settled = None;
        }
        let seen = Seen {
            visible: self.visible,
            count: self.layout.count,
            order: (pane.lens.hidden, pane.lens.hidden_last),
            child: child.clone(),
            cursor: (pane.cursor, pane.listing),
            window_miss: pane.window_miss,
            shown_child: self.seen.shown_child.clone(),
        };
        let first = self.seen == Seen::default() && self.tracks.views().is_empty();
        if first {
            let cursor = Self::cursor(pane, &child);
            self.host
                .show_cursor_row(cursor, self.answered(&pane.lens, &child), false);
            self.refresh(pane, ports);
        } else if seen.visible != self.seen.visible
            || seen.count != self.seen.count
            || seen.order != self.seen.order
        {
            if seen.visible && !self.seen.visible && child == self.seen.child {
                // The cursor's folder may have answered while the view was hidden.
                let answered = self.answered(&pane.lens, &child);
                self.host
                    .peek_landed(Self::cursor(pane, &child), answered, ports.swap);
            }
            self.refresh(pane, ports);
        }
        if !first && seen.child != self.seen.child {
            ports.preview.ask_cursor_thumb();
            self.refresh(pane, ports);
            self.move_third(pane, ports, false, now);
        } else if !first
            && (seen.cursor != self.seen.cursor || self.seen.window_miss && !pane.window_miss)
        {
            ports.preview.ask_cursor_thumb();
            self.move_third(pane, ports, false, now);
            ports.preview.follow_selection();
        }
        if pane.cursor_row.is_some() != self.host.shown.has_row {
            self.move_third(pane, ports, false, now);
        }
        self.seen = Seen {
            shown_child: self.host.shown.child.clone(),
            ..seen
        };
        if self.seen.shown_child != seen.shown_child {
            self.refresh(pane, ports);
        }
        self.rebuild(pane);
    }

    /// The view shown or hidden; becoming visible asks for everything, since nothing else changed.
    pub fn set_visible(
        &mut self,
        visible: bool,
        pane: &PaneView<'_>,
        ports: &mut Ports<'_>,
        now: u64,
    ) {
        self.visible = visible;
        if !visible {
            self.leave_edge();
        }
        self.sync(pane, ports, now);
    }

    /// A page over the view: nothing is asked or built until the sync that reveals it, which reads each folder again.
    pub fn park(&mut self) {
        self.visible = false;
        self.seen.visible = false;
        self.drawn.clear();
        self.leave_edge();
    }

    fn leave_edge(&mut self) {
        self.host.edge.hovered = false;
        if self.host.edge.dragging {
            self.edge_release();
        }
    }

    fn rebuild(&mut self, pane: &PaneView<'_>) {
        let shown = tracks::Shown {
            host: &self.host,
            settings: self.settings,
            window_miss: pane.window_miss,
            blank: !self.defer_cursor
                && match pane.cursor_row {
                    Some(row) => !row.dir && !self.settings.column,
                    None => !(pane.window_miss || pane.filter_hid_cursor || pane.in_flight),
                },
        };
        self.tracks
            .rebuild(&self.layout, pane.lens, &self.peeks, &self.landing, shown);
    }
}
