//! Choose the held rows a view switch lands on when its refresh window is refused.
use super::refresh_viewport::ViewportLayout;
use crate::{
    grid::layout::Layout,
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

    /// The offset that leaves the fewest loading rows in this view, on the cursor whenever its own run serves.
    fn settle(&self, view: ViewportLayout, scroll: f32, rank: usize, prior: (usize, usize)) -> f32 {
        let held = self.held;
        let contain = || view.scroll_for(scroll, Some(Reveal::Contain(rank)));
        if held.rows.is_empty() {
            return contain();
        }
        let within =
            |at, (first, last)| view.scroll_for(scroll, Some(Reveal::Within { at, first, last }));
        if self.shown.is_none() && !held.indexed() {
            let run = (held.start, held.start + held.rows.len() - 1);
            return within(self.holds(rank).then_some(rank), run);
        }
        let total = self.total();
        // A run too short for the Grid tries every tile row within one view of the cursor, or of the run without one.
        let place = |at: Option<usize>, run: Run| match view {
            ViewportLayout::Grid(grid) => {
                let (from, to) = at.map_or(run, |at| (at, at));
                let top = (from / grid.columns).saturating_sub(grid.visible_rows());
                grid.place_short(at, run, top..to / grid.columns + 1, |drawn| {
                    drawn.filter(|&rank| self.holds(rank)).count()
                })
                .unwrap_or_else(|| within(at, run))
            }
            ViewportLayout::List { .. } => within(at, run),
        };
        let blanks = |scroll| view.drawn_at(scroll).filter(|&rank| !self.holds(rank));
        let prior = prior.0.min(total)..prior.1.min(total);
        let committed = self
            .runs(prior.clone())
            .max_by_key(|&(first, last)| (last - first, Reverse(first)));
        let mut pick = None;
        if let Some((first, last)) = self.run_at(rank) {
            let offset = place(Some(rank), (first, last));
            let (line, page) = view.line_and_page();
            let (mut missing, mut on_its_row) = (0, true);
            for blank in blanks(offset) {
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
                return offset;
            }
            pick = Some(((missing, Reverse(usize::MAX)), offset));
        }
        // The committed run answers in the rows on screen; only a run too short for this view walks the rest.
        for run in committed.into_iter().chain(self.runs(0..total)) {
            let offset = place(None, run);
            let missing = blanks(offset).count();
            if missing == 0 {
                return offset;
            }
            let score = (missing, Reverse(run.1 - run.0));
            if pick.is_none_or(|(best, _)| score < best) {
                pick = Some((score, offset));
            }
        }
        pick.map_or_else(contain, |(_, offset)| offset)
    }
}

impl ViewportLayout {
    /// The offset a frame draws at. A refused view switch chooses here, so a resize in the same frame is already measured.
    pub(crate) fn settle(
        self,
        scroll: f32,
        reveal: Option<Reveal>,
        held: &Held,
        shown: Option<&[usize]>,
    ) -> f32 {
        match reveal {
            Some(Reveal::Refused { rank, prior }) => {
                Ranks { shown, held }.settle(self, scroll, rank, prior)
            }
            _ => self.scroll_for(scroll, reveal),
        }
    }

    fn scroll_for(self, scroll: f32, reveal: Option<Reveal>) -> f32 {
        match self {
            Self::Grid(layout) => layout.scroll_for(scroll, reveal),
            Self::List { row, height, total } => reveal.map_or(scroll, |reveal| {
                reveal.list_scroll(scroll, row, height, total)
            }),
        }
    }

    fn drawn_at(self, scroll: f32) -> Range<usize> {
        match self {
            Self::Grid(layout) => layout.drawn(scroll),
            Self::List { row, height, total } => {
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

impl Layout {
    pub(crate) fn settle(
        self,
        scroll: f32,
        reveal: Option<Reveal>,
        held: &Held,
        shown: Option<&[usize]>,
    ) -> f32 {
        ViewportLayout::Grid(self).settle(scroll, reveal, held, shown)
    }
}
