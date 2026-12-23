//! What ends a swap still on its way: a place the user opens over its listing, and a right backend that dies before its turn.
//! Each is taken down as it happens, so no late reply decides which folder the user meant. The right side's turn is here too.
use super::{failed, leaving, resting, same, Kind, Shell, Stage, Swap};
use gpui::App;

impl Shell {
    /// Recent or a tag place opens over `side`: a swap still moving that side ends here. The left one gets its history
    /// and order back, as it never reached the right one's folder. Names the folder a listing still out leaves below.
    pub(crate) fn swap_covered(&mut self, side: usize) -> Option<String> {
        let swap = self.dual_focus.swap.as_ref()?;
        let out = swap.moving()
            && side == usize::from(swap.stage == Stage::Right)
            && self.swap_heads(side, swap);
        let own = (out && side == 0).then(|| swap.sides[0].clone());
        if out && let Some(swap) = &mut self.dual_focus.swap {
            swap.stage = Stage::Ending;
        }
        let host = self.panes[side].as_mut()?;
        let Some(own) = own else {
            return host.pane.busy().then(|| host.pane.place().to_owned());
        };
        host.nav.history = own.before;
        host.nav.order = own.order;
        if failed(host) {
            host.pane.state.target.clone_from(&own.stand.folder);
        }
        Some(own.stand.folder)
    }

    /// A tag place opens over `side`: the folder a swap still waits for there is dropped with whatever its answer says, so
    /// a late refusal closes no search.
    pub(crate) fn swap_tagged(&mut self, side: usize) -> Option<String> {
        let below = self.swap_covered(side)?;
        self.deadlines[side] = None;
        let host = self.panes[side].as_mut()?;
        if host.pane.busy() && matches!(host.pane.state.kind, Kind::Error | Kind::Locked) {
            // The error of the folder before it was on its way out with this request.
            host.pane.state = Default::default();
        }
        host.nav.restore = None;
        host.nav.discard_anchor();
        host.pane.swap.end(host.pane.now(), "search");
        Some(below)
    }

    /// Runs before a dying backend closes the search on `side` and drops its request, which would read as a newer choice.
    pub(crate) fn swap_dying(&mut self, side: usize, cx: &App) {
        let (Some(swap), Some(host)) = (&self.dual_focus.swap, &self.panes[side]) else {
            return;
        };
        let kept = same(resting(host), &swap.sides[1].stand.folder);
        let lost = side == 1 && swap.stage == Stage::Left && (kept || self.swap_waits(swap, cx));
        if lost && let Some(swap) = &mut self.dual_focus.swap {
            swap.lost = true;
        }
    }

    /// The right side waits for its turn as it stood at the press; a folder it asked for before then may since be refused.
    pub(super) fn swap_waits(&self, swap: &Swap, cx: &App) -> bool {
        let own = &swap.sides[1];
        let (Some(host), Some(mut stand)) = (self.panes[1].as_ref(), self.swap_stand(1, cx)) else {
            return false;
        };
        if stand != own.stand && failed(host) {
            stand.folder.clone_from(&host.pane.state.target);
        }
        swap.lost || (stand == own.stand && host.nav.history == own.before)
    }

    /// The right side leaves now, so its Back step is the row and line it shows now, not those at the press.
    pub(super) fn swap_turn(&mut self) {
        let (Some(swap), Some(host)) = (&mut self.dual_focus.swap, &mut self.panes[1]) else {
            return;
        };
        swap.stage = Stage::Right;
        let own = &mut swap.sides[1];
        // A folder refused since the press was never stood in: its step stays the one it was owed.
        if failed(host) {
            return;
        }
        let (entry, stood) = leaving(host, &own.stand.folder);
        // Asked for again with no row owed and none drawn, it leaves only a blank step, so the press's stays then too.
        let known = stood || !entry.name.is_empty();
        if known && same(&entry.path, &own.stand.folder) {
            (own.entry, own.stood) = (entry, stood);
        }
    }
}
