//! Choose the held rows a view switch lands on when its refresh window is refused.
use super::refresh_viewport::ViewportLayout;
use crate::{
    grid::{geometry::loading_order, layout::Layout},
    list::{
        pane::{Grow, Held},
        Reveal,
    },
};
use std::{cmp::Reverse, ops::Range};

/// One unbroken stretch of held rows: its first and last rank, and how many held ranks come before it.
#[derive(Clone, Copy)]
struct Run {
    first: usize,
    last: usize,
    before: usize,
}

impl Run {
    fn len(self) -> usize {
        self.last - self.first + 1
    }
}

/// Every run of held ranks in order, at most one per held row, so counting the held ranks of a span is two searches.
struct Runs(Vec<Run>);

impl Runs {
    fn new(held: &Held, shown: Option<&[usize]>) -> Self {
        let mut runs: Vec<Run> = Vec::new();
        let mut count = 0;
        let mut push = |rank| {
            match runs.last_mut() {
                Some(run) if run.last + 1 == rank => run.last = rank,
                _ => runs.push(Run {
                    first: rank,
                    last: rank,
                    before: count,
                }),
            }
            count += 1;
        };
        match shown {
            Some(rows) => rows
                .iter()
                .enumerate()
                .filter(|&(_, &index)| held.row(index).is_some())
                .for_each(|(rank, _)| push(rank)),
            // Without a filter the held rows name their own ranks, in order.
            None => (0..held.rows.len())
                .map(|at| held.index_at(at))
                .filter(|&rank| rank < held.total)
                .for_each(push),
        }
        Self(runs)
    }

    /// The run that holds a rank.
    fn at(&self, rank: usize) -> Option<Run> {
        let after = self.0.partition_point(|run| run.first <= rank);
        let run = *self.0[..after].last()?;
        (rank <= run.last).then_some(run)
    }

    fn held_below(&self, rank: usize) -> usize {
        let after = self.0.partition_point(|run| run.first < rank);
        self.0[..after]
            .last()
            .map_or(0, |run| run.before + rank.min(run.last + 1) - run.first)
    }

    fn held(&self, span: Range<usize>) -> usize {
        self.held_below(span.end) - self.held_below(span.start)
    }

    fn loading(&self, span: Range<usize>) -> usize {
        span.len() - self.held(span)
    }

    /// The offset with the least share of loading rows in this view, on the cursor whenever its own run serves.
    fn settle(&self, view: ViewportLayout, scroll: f32, rank: usize, prior: Range<usize>) -> f32 {
        // A run too short for the Grid tries every tile row within one view of the cursor, or of the run without one.
        let place = |at: Option<usize>, run: Run| {
            let short = if let ViewportLayout::Grid(grid) = view {
                let (from, to) = at.map_or((run.first, run.last), |at| (at, at));
                let top = (from / grid.columns).saturating_sub(grid.visible_rows());
                let nearby = top..to / grid.columns + 1;
                grid.place_short(at, (run.first, run.last), nearby, |drawn| self.held(drawn))
            } else {
                None
            };
            short.unwrap_or_else(|| view.within(scroll, at, (run.first, run.last)))
        };
        let meets = |run: &Run| run.first < prior.end && run.last >= prior.start;
        let committed = (self.0.iter().copied())
            .filter(|run| !prior.is_empty() && meets(run))
            .max_by_key(|run| (run.len(), Reverse(run.first)));
        let mut focus = None;
        if let Some(run) = self.at(rank) {
            let offset = place(Some(rank), run);
            let (line, page) = view.line_and_page();
            let drawn = view.drawn_at(offset);
            let missing = self.loading(drawn.clone());
            let start = rank / line * line;
            let own = start.max(drawn.start)..(start + line).min(drawn.end);
            let on_its_row = missing == self.loading(own);
            // Focus the user can see never leaves the screen while its run covers all the old view drew.
            let covers_prior =
                prior.contains(&rank) && run.first <= prior.start && run.last + 1 >= prior.end;
            let overlaps = !prior.is_empty() && meets(&run);
            let serves = committed.is_none() || overlaps || run.len() >= page;
            // Any other focus stays when only the unheld neighbors on its own tile row are blank.
            if covers_prior || missing == 0 || (on_its_row && serves) {
                return offset;
            }
            focus = Some(((missing, drawn.len()), offset));
        }
        let mut pick: Option<((usize, usize), usize, f32)> = None;
        // The committed run answers in the rows on screen; only a run too short for this view walks the rest.
        for run in committed.into_iter().chain(self.0.iter().copied()) {
            let offset = place(None, run);
            let drawn = view.drawn_at(offset);
            let share = (self.loading(drawn.clone()), drawn.len());
            if share.0 == 0 {
                return offset;
            }
            if pick.is_none_or(|(best, len, _)| {
                loading_order(share, best).then(len.cmp(&run.len())).is_lt()
            }) {
                pick = Some((share, run.len(), offset));
            }
        }
        let Some((share, _, offset)) = pick else {
            return view.scroll_for(scroll, Some(Reveal::Contain(rank)));
        };
        // Focus gives way only to a view with fewer loading rows and a smaller share of them.
        match focus {
            Some((own, kept)) if share.0 >= own.0 || loading_order(share, own).is_ge() => kept,
            _ => offset,
        }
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
            Some(Reveal::Refused { rank, prior }) => self.refused(scroll, rank, prior, held, shown),
            _ => self.scroll_for(scroll, reveal),
        }
    }

    fn refused(
        self,
        scroll: f32,
        rank: usize,
        prior: (usize, usize),
        held: &Held,
        shown: Option<&[usize]>,
    ) -> f32 {
        if held.rows.is_empty() {
            return self.scroll_for(scroll, Some(Reveal::Contain(rank)));
        }
        if shown.is_none() && !held.indexed() {
            let run = (held.start, held.start + held.rows.len() - 1);
            let at = held.row(rank).map(|_| rank);
            return self.within(scroll, at, run);
        }
        let total = shown.map_or(held.total, <[usize]>::len);
        let prior = prior.0.min(total)..prior.1.min(total);
        Runs::new(held, shown).settle(self, scroll, rank, prior)
    }

    fn within(self, scroll: f32, at: Option<usize>, (first, last): (usize, usize)) -> f32 {
        self.scroll_for(scroll, Some(Reveal::Within { at, first, last }))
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

#[cfg(test)]
mod tests {
    use super::{Held, Range, Runs};
    use flea::protocol::RowFacts;

    #[test]
    fn run_counts_match_a_walk_over_every_rank() {
        let mut seed = 28u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        for _ in 0..400 {
            let total = 1 + next(300);
            let density = 1 + next(9);
            let rows = (0..total).filter(|_| next(10) < density);
            let held = Held {
                listing: 1,
                total,
                start: 0,
                rows: rows
                    .map(|index| RowFacts {
                        listing_index: Some(index),
                        ..Default::default()
                    })
                    .collect(),
            };
            let mut ranked: Vec<_> = (0..total).collect();
            for at in 1..total {
                ranked.swap(at, next(at + 1));
            }
            for shown in [None, Some(&ranked[..]), Some(&ranked[..total / 2])] {
                let ranks = shown.map_or(total, <[usize]>::len);
                let holds = |rank: &usize| {
                    let index = shown.map_or(*rank, |rows| rows[*rank]);
                    held.row(index).is_some()
                };
                let runs = Runs::new(&held, shown);
                assert!(runs.0.len() <= held.rows.len());
                for _ in 0..20 {
                    let (a, b) = (next(ranks + 1), next(ranks + 1));
                    let span: Range<usize> = a.min(b)..a.max(b);
                    let walked = span.clone().filter(holds).count();
                    assert_eq!(runs.held(span.clone()), walked, "{span:?} of {ranks}");
                }
                for rank in 0..ranks {
                    let run = runs.at(rank).map(|run| run.first..run.last + 1);
                    assert_eq!(run.is_some(), holds(&rank), "{rank}");
                    assert!(run.is_none_or(|mut run| run.contains(&rank) && run.all(|r| holds(&r))));
                }
            }
        }
    }
}
