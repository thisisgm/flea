//! Choose the held rows a view switch lands on when its refresh window is refused.
use super::{refresh_viewport::ViewportLayout, view::ListingView};
use crate::{
    grid::Shown,
    list::{
        pane::{Grow, Held},
        Reveal,
    },
};
use std::{cmp::Reverse, ops::Range};

/// The first and last rank of one unbroken stretch of held rows.
type Run = (usize, usize);

/// The ranks a view draws, over the rows the listing holds.
struct Ranks<'a> {
    shown: Option<&'a [usize]>,
    held: &'a Held,
}

impl Ranks<'_> {
    fn total(&self) -> usize {
        self.shown.map_or(self.held.total, <[usize]>::len)
    }

    fn holds(&self, rank: usize) -> bool {
        let index = match self.shown {
            Some(rows) => rows.get(rank).copied(),
            None => Some(rank),
        };
        index.is_some_and(|index| self.held.row(index).is_some())
    }

    fn next_held(&self, mut ranks: Range<usize>) -> Option<usize> {
        if self.shown.is_some() {
            return ranks.find(|&rank| self.holds(rank));
        }
        // Without a filter the held rows name their own ranks, so a gap costs one search instead of a walk.
        let rows = &self.held.rows;
        let at = rows.partition_point(|row| row.listing_index < Some(ranks.start));
        (at < rows.len())
            .then(|| self.held.index_at(at))
            .filter(|&rank| rank < ranks.end)
    }

    fn run_at(&self, rank: usize) -> Option<Run> {
        if !self.holds(rank) {
            return None;
        }
        let (mut first, mut last) = (rank, rank);
        while first > 0 && self.holds(first - 1) {
            first -= 1;
        }
        while self.holds(last + 1) {
            last += 1;
        }
        Some((first, last))
    }

    /// The runs that hold a rank of the span, each whole and in order.
    fn runs(&self, span: Range<usize>) -> impl Iterator<Item = Run> + '_ {
        let mut from = span.start;
        std::iter::from_fn(move || {
            let run = self.run_at(self.next_held(from..span.end)?)?;
            from = run.1 + 1;
            Some(run)
        })
    }
}

impl ViewportLayout {
    fn drawn_by(self, scroll: f32, reveal: Reveal) -> Range<usize> {
        match self {
            Self::Grid(layout) => layout.drawn(layout.scroll_for(scroll, Some(reveal))),
            Self::List { row, height, total } => {
                let scroll = reveal.list_scroll(scroll, row, height, total);
                let (first, end) = Grow::default().span(scroll, height, row, total);
                first..end
            }
        }
    }

    /// The ranks on one line, and the most lines a view straddles in ranks.
    fn line_and_page(self) -> (usize, usize) {
        match self {
            Self::Grid(layout) => (layout.columns, layout.visible_rows() * layout.columns),
            Self::List { row, height, .. } => (1, ((height / row).ceil() as usize).max(1)),
        }
    }
}

impl ListingView {
    /// The reveal that leaves the fewest loading rows in the view being switched to, on the cursor whenever its own run serves.
    pub(super) fn held_reveal(
        &self,
        held: &Held,
        rank: usize,
        prior: (usize, usize),
        awaiting_layout: bool,
    ) -> Reveal {
        let ranks = Ranks {
            shown: self.shown(),
            held,
        };
        if held.rows.is_empty() {
            return Reveal::Contain(rank);
        }
        let within = |at, (first, last)| Reveal::Within { at, first, last };
        if ranks.shown.is_none() && !held.indexed() {
            let run = (held.start, held.start + held.rows.len() - 1);
            return within(ranks.holds(rank).then_some(rank), run);
        }
        let total = ranks.total();
        let layout = self.switched_layout(total, awaiting_layout);
        let ranks = &ranks;
        // A run too short for the Grid settles its row here, on every held rank, and prepaint draws that row.
        let place = |at, run| match layout {
            ViewportLayout::Grid(grid) => grid
                .place_short(at, run, |drawn| {
                    drawn.filter(|&rank| ranks.holds(rank)).count()
                })
                .unwrap_or(within(at, run)),
            ViewportLayout::List { .. } => within(at, run),
        };
        let blanks = |reveal| {
            layout
                .drawn_by(self.scroll_y(), reveal)
                .filter(|&rank| !ranks.holds(rank))
        };
        let prior = prior.0.min(total)..prior.1.min(total);
        let committed = ranks
            .runs(prior.clone())
            .max_by_key(|&(first, last)| (last - first, Reverse(first)));
        let mut pick = None;
        if let Some((first, last)) = ranks.run_at(rank) {
            let reveal = place(Some(rank), (first, last));
            let (line, page) = layout.line_and_page();
            let (mut missing, mut on_its_row) = (0, true);
            for blank in blanks(reveal) {
                missing += 1;
                on_its_row &= blank / line == rank / line;
            }
            // Focus the user can see never leaves the screen while its run covers all the old view drew.
            let covers_prior =
                prior.contains(&rank) && first <= prior.start && last + 1 >= prior.end;
            let overlaps = !prior.is_empty() && first < prior.end && last >= prior.start;
            let serves = committed.is_none() || overlaps || last - first + 1 >= page;
            // Any other focus stays when only the unheld neighbors on its own tile row are blank.
            if covers_prior || missing == 0 || (on_its_row && serves) {
                return reveal;
            }
            pick = Some(((missing, Reverse(usize::MAX)), reveal));
        }
        // The committed run answers in the rows on screen; only a run too short for this view walks the rest.
        for run in committed.into_iter().chain(ranks.runs(0..total)) {
            let reveal = place(None, run);
            let missing = blanks(reveal).count();
            if missing == 0 {
                return reveal;
            }
            let score = (missing, Reverse(run.1 - run.0));
            if pick.is_none_or(|(best, _)| score < best) {
                pick = Some((score, reveal));
            }
        }
        pick.map_or(Reveal::Contain(rank), |(_, reveal)| reveal)
    }

    // Before its first frame the new view takes the body the old one left: Grid also covers the List header.
    fn switched_layout(&self, total: usize, awaiting_layout: bool) -> ViewportLayout {
        let state = self.drawn();
        let metrics = state.file_metrics();
        let list = state.drawn.bounds.size;
        if self.view_mode() == "grid" {
            let mut grid = self.grid_view();
            if awaiting_layout && f32::from(list.width) > 0. {
                grid.size = (
                    f32::from(list.width),
                    f32::from(list.height) + metrics.header,
                );
            }
            return ViewportLayout::Grid(grid.layout(Shown::All(total)));
        }
        let grid = self.surface.state.borrow().bounds.size;
        let height = if awaiting_layout && f32::from(grid.width) > 0. {
            f32::from(grid.height) - metrics.header
        } else {
            f32::from(list.height)
        };
        ViewportLayout::List {
            row: metrics.row,
            height,
            total,
        }
    }
}
