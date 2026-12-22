use super::{Held, Requests, WindowRequest, BUFFER, MARGIN};

const MAX_RUNWAY_BIAS: usize = BUFFER / 2;

impl Requests {
    pub fn wanted(&mut self, held: &Held, first: usize, visible: usize) -> Option<WindowRequest> {
        self.wanted_with_bias(held, first, visible, 0)
    }

    pub(crate) fn wanted_scrolling(
        &mut self,
        held: &Held,
        first: usize,
        visible: usize,
        moving: bool,
    ) -> Option<WindowRequest> {
        let previous = self.scrolling_from.replace((held.listing, first));
        let bias = previous
            .filter(|(listing, _)| moving && *listing == held.listing)
            .map_or(0, |(_, previous)| {
                let distance = first
                    .abs_diff(previous)
                    .saturating_mul(3)
                    .min(MAX_RUNWAY_BIAS);
                if first >= previous {
                    distance as isize
                } else {
                    -(distance as isize)
                }
            });
        self.wanted_with_bias(held, first, visible, bias)
    }

    fn wanted_with_bias(
        &mut self,
        held: &Held,
        first: usize,
        visible: usize,
        bias: isize,
    ) -> Option<WindowRequest> {
        self.keep_sparse_span(held, first, visible);
        if self.outstanding.is_some() || held.total == 0 {
            return None;
        }
        let last = first.saturating_add(visible).min(held.total);
        let end = held.start.saturating_add(held.rows.len()).min(held.total);
        if self.hold_initial_window(held, first, last) {
            return None;
        }
        let before = MARGIN.saturating_add(bias.min(0).unsigned_abs());
        let after = MARGIN.saturating_add(bias.max(0) as usize);
        let drifted = held.indexed()
            || held.rows.is_empty()
            || first < held.start
            || (first.saturating_sub(held.start) < before && held.start > 0)
            || (end.saturating_sub(last) < after && end < held.total);
        if !drifted {
            return None;
        }
        let request = WindowRequest {
            start: first.saturating_sub(BUFFER.saturating_add_signed(-bias)),
            count: visible.saturating_add(2 * BUFFER),
            listing: held.listing,
        };
        self.begin(request)
    }
}
