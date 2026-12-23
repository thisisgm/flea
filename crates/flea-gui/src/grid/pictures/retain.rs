//! Which undrawn pictures a pane keeps: the ones nearest the viewport, inside a record cap and a pixel budget.
use super::{surface::Want, Map, Slot, CAP, GRID_CUSHION, LIST_CAP};
use foldhash::HashSet;
use std::cmp::Reverse;

const EDGE: u64 = flea::ui_logic_preview_core::thumbs::CACHE_SIZE as u64;

// A Grid's everyday working set: 16 MiB of BGRA.
const WORKING: u64 = 64 * EDGE * EDGE;
// The largest tiles may grow it to one drawn screen and one of scroll-back, never past 32 MiB.
pub(super) const PIXELS: u64 = 128 * EDGE * EDGE;

/// The pixels a pane may hold, offscreen rows giving way first; drawn rows always stay.
pub(super) fn pixel_budget(map: &Map) -> u64 {
    let Some(edge) = map.target.map(|edge| u64::from(edge.max(1))) else {
        return PIXELS;
    };
    let slots = map.slot_cap() as u64;
    if map.list {
        return slots * edge.min(EDGE).pow(2);
    }
    let tile = edge.saturating_pow(2);
    let screens = (map.drawn.as_ref().map_or(0, Want::count) as u64).saturating_mul(2);
    slots
        .saturating_mul(tile)
        .min(screens.saturating_mul(tile).clamp(WORKING, PIXELS))
}

/// Forgets the pictures farthest from the viewport until the held pixels fit `budget`; drawn rows always stay.
pub(super) fn evict(map: &mut Map, wanted: &[usize], budget: u64) {
    let mut pixels = map.retained_pixels();
    while pixels > budget {
        let Some(freed) = map.evict_spare() else {
            break;
        };
        pixels -= freed;
    }
    if pixels <= budget {
        return;
    }
    let mut gone = map.leaving(wanted, |slot| matches!(slot, Slot::Ready { .. }));
    let over = gone.iter().position(|row| {
        let fits = pixels <= budget;
        if !fits {
            pixels -= map.slots.get(row).map_or(0, Slot::pixels);
        }
        fits
    });
    gone.truncate(over.unwrap_or(gone.len()));
    map.forget_all(gone);
}

impl Map {
    pub(super) fn slot_cap(&self) -> usize {
        if self.list {
            LIST_CAP
        } else {
            let drawn = self.drawn.as_ref().map_or(0, Want::count);
            drawn
                .saturating_mul(2)
                .saturating_add(GRID_CUSHION)
                .min(CAP)
        }
    }

    /// Holds the record cap and the pixel budget now, so no decode waits for a refinement pass to be paid for.
    pub(super) fn trim(&mut self) {
        let cap = self.slot_cap();
        while self.order.len() + self.carried.len() + self.left_len() > cap
            && self.evict_spare().is_some()
        {}
        let over = self.order.len().saturating_sub(cap);
        if over > 0 {
            // An asked row keeps its record until the demand owner cancels the backend job.
            let mut gone = self.leaving(&[], |slot| !matches!(slot, Slot::Asked { .. }));
            gone.truncate(over);
            self.forget_all(gone);
        }
        let budget = pixel_budget(self);
        evict(self, &[], budget);
    }

    // The undrawn rows `leaves` picks, farthest from the viewport first and oldest first at one distance.
    fn leaving(&self, wanted: &[usize], leaves: impl Fn(&Slot) -> bool) -> Vec<usize> {
        let mut keep: HashSet<usize> = wanted.iter().copied().collect();
        if let Some(drawn) = &self.drawn {
            keep.extend(drawn.rows());
        }
        let mut rows: Vec<usize> = self
            .order
            .iter()
            .copied()
            .filter(|row| !keep.contains(row) && self.slots.get(row).is_some_and(&leaves))
            .collect();
        if let Some(drawn) = &self.drawn {
            let away = drawn.away(CAP);
            rows.sort_by_key(|row| Reverse(away(*row)));
        }
        rows
    }

    fn forget_all(&mut self, rows: Vec<usize>) {
        let gone: HashSet<usize> = rows.iter().copied().collect();
        self.order.retain(|row| !gone.contains(row));
        for row in rows {
            self.forget_slot(row);
        }
    }
}
