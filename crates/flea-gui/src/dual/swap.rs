//! Swap panes: each Dual pane opens the other's folder as its own navigation, so Back undoes it per pane.
//! The left one lands before the right one moves, and a side that cannot open puts both back where they were.
//! One swap owns both panes from the press until every reply it caused has settled, and holds the saved session until then.
use crate::{
    navigation::{
        folder_state::Order,
        history::{trim_slash, Entry, History, Restore, Stack, MAX},
    },
    pane::Kind,
    state::Shell,
    window::{lifecycle::Phase, navigate::Step, pane::PaneHost, startup::View},
};
use gpui::{App, Context, Window};

mod newer;

/// What one side showed at the press: a choice made there since then changes it, and is never overwritten.
#[derive(Clone, PartialEq)]
struct Stand {
    folder: String,
    recent: bool,
    search: Option<u64>,
    trash: bool,
    tab: Option<u64>,
}

#[derive(Clone)]
struct Side {
    stand: Stand,
    /// The Back step the swap owes this side.
    entry: Entry,
    /// The side stood in that folder, so writing the step makes its older visits stale.
    stood: bool,
    /// The history a failed swap gives back.
    before: History,
    order: Order,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Left,
    Right,
    /// Landed, undone or given up: no pane moves any more, and the saved pair waits for the replies still out.
    Ending,
}

/// One swap: the left side is out first, then the right one.
pub struct Swap {
    sides: [Side; 2],
    stage: Stage,
    /// The right backend died before its turn, with that side still on the folder it had at the press.
    lost: bool,
}

pub(super) fn same(one: &str, other: &str) -> bool {
    trim_slash(one) == trim_slash(other)
}

/// Recent, Search or a tag place, which list over the folder below them.
pub(super) fn over(host: &PaneHost) -> bool {
    host.recent.on || searching(host)
}

/// Its rows are the answer to the last thing it asked for.
fn answered(host: &PaneHost) -> bool {
    matches!(host.pane.state.kind, Kind::Ready | Kind::Empty)
        && host.pane.swap.pending.as_ref().is_none_or(|pending| {
            pending.options.search || (pending.options.in_place && pending.path == host.pane.path())
        })
}

fn searching(host: &PaneHost) -> bool {
    host.search.owner.active() && !host.search.owner.session.leaving
}

/// The folder a pane rests on: a listing still out counts, while Recent and Search rest on the folder they opened over.
pub(super) fn resting(host: &PaneHost) -> &str {
    let from = &host.search.owner.session.from;
    if host.recent.on && !host.recent.from.is_empty() {
        &host.recent.from
    } else if searching(host) && !from.is_empty() {
        from
    } else {
        host.pane.place()
    }
}

pub(super) fn failed(host: &PaneHost) -> bool {
    !host.pane.busy() && matches!(host.pane.state.kind, Kind::Error | Kind::Locked)
}

/// The folder a pane last asked for, which a refused listing still names.
fn asked(host: &PaneHost) -> &str {
    if failed(host) {
        &host.pane.state.target
    } else {
        resting(host)
    }
}

/// The Back step out of `folder` and whether the pane stood there; the rows of a history or a search name no row of it.
fn leaving(host: &mut PaneHost, folder: &str) -> (Entry, bool) {
    if over(host) {
        return (Entry::new(folder, "", 0), true);
    }
    host.prepare_grid_anchor();
    host.nav.leaving(&host.pane)
}

impl Swap {
    fn to(&self, side: usize) -> &str {
        &self.sides[1 - side].stand.folder
    }

    pub(crate) fn moving(&self) -> bool {
        self.stage != Stage::Ending
    }
}

impl Shell {
    /// Quiet outside Dual, on one folder in both panes, and while either pane cannot navigate.
    pub(crate) fn swap_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view != View::Dual || self.lifecycle.phase() != Phase::Open {
            return;
        }
        // A repeat would snapshot a half swapped pair, so it waits for the first swap's replies.
        let busy = |host: &PaneHost| host.pane.busy();
        if self.dual_focus.swap.as_ref().is_some_and(Swap::moving)
            || (self.dual_focus.swap.is_some() && self.panes.iter().flatten().any(busy))
        {
            return;
        }
        let (Some(left), Some(right)) = (self.swap_side(0, cx), self.swap_side(1, cx)) else {
            return;
        };
        if left.stand.folder.is_empty()
            || right.stand.folder.is_empty()
            || same(&left.stand.folder, &right.stand.folder)
        {
            return;
        }
        self.dual_focus.swap = Some(Swap {
            sides: [left, right],
            stage: Stage::Left,
            lost: false,
        });
        self.swap_open(0, window, cx);
    }

    /// A side ready to take part: its backend is alive and its Trash waits on no answer.
    fn swap_side(&mut self, side: usize, cx: &App) -> Option<Side> {
        let confirming = self
            .trash
            .as_ref()
            .is_some_and(|trash| trash.side == side && trash.pane.read(cx).view().confirming);
        if self.swap_dead(side) || confirming {
            return None;
        }
        let stand = self.swap_stand(side, cx)?;
        let host = self.panes[side].as_mut()?;
        let (entry, stood) = leaving(host, &stand.folder);
        Some(Side {
            entry,
            stood,
            before: host.nav.history.clone(),
            order: host.folder_order(),
            stand,
        })
    }

    fn swap_stand(&self, side: usize, cx: &App) -> Option<Stand> {
        let host = self.panes[side].as_ref()?;
        Some(Stand {
            folder: resting(host).to_owned(),
            recent: host.recent.on,
            search: searching(host).then_some(host.search.owner.session.r#gen),
            trash: self
                .trash
                .as_ref()
                .is_some_and(|trash| trash.side == side && trash.pane.read(cx).view().opened),
            tab: self.active_tab_identity(side),
        })
    }

    /// A backend that failed drains next, and only then can its pane start another one.
    fn swap_draining(&self, side: usize) -> bool {
        self.panes[side].as_ref().is_some_and(|host| {
            !host.stopped
                && !host.pane.busy()
                && host.pane.state.kind == Kind::Error
                && self.surfaces[side].backend_lost()
        })
    }

    fn swap_dead(&self, side: usize) -> bool {
        self.swap_draining(side)
            || self.panes[side]
                .as_ref()
                .is_none_or(|host| host.stopped || host.backend.is_none())
    }

    // The Back step is written here: an ordinary open records the root a history or a search lists over.
    fn swap_open(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(swap) = &self.dual_focus.swap else {
            return;
        };
        let own = &swap.sides[side];
        let mut history = own.before.clone();
        if own.stood {
            history.leave(&own.entry.path);
        }
        history.push(Stack::Back, own.entry.clone());
        history.forward.clear();
        let to = swap.to(side).to_owned();
        let _ = self.step(side, Step::Open(to), window, cx);
        if let Some(host) = self.panes[side].as_mut() {
            host.nav.history = history;
        }
        self.settle_swap(window, cx);
    }

    /// Runs after every reply and when Dual is left: moves the right side once the left one landed, and undoes a swap that cannot finish.
    pub(crate) fn settle_swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(swap) = &self.dual_focus.swap else {
            return;
        };
        if self.lifecycle.phase() != Phase::Open {
            return;
        }
        if !swap.moving() {
            self.remember_dual();
            return;
        }
        let crossed = swap.stage == Stage::Right;
        let side = usize::from(crossed);
        let heads = self.swap_heads(side, swap);
        let covered = self.panes[side].as_ref().is_some_and(over);
        // A newer place on the side still out is the user's, so the swap ends where it is.
        if !heads || covered {
            if covered {
                self.swap_covered(side);
            }
            self.swap_end();
            return;
        }
        // The other side still takes part: the left one where the swap put it, the right one where it was at the press.
        let partner = if crossed {
            self.swap_stays(swap, cx)
        } else {
            self.swap_waits(swap, cx)
        };
        let landed = self.swap_landed(side, swap.to(side));
        // Leaving Dual gives up a swap whose right side never moved; one already past that finishes.
        let left_dual = self.view != View::Dual && !crossed;
        if left_dual || landed == Some(false) || (partner && self.swap_dead(1 - side)) {
            if !(self.swap_draining(side) || (crossed && partner && self.swap_draining(0))) {
                self.swap_undo([!crossed || partner, crossed], window, cx);
            }
            return;
        }
        if landed.is_none() {
            return;
        }
        let kept = same(
            self.panes[1].as_ref().map_or("", resting),
            &swap.sides[1].stand.folder,
        );
        if !crossed && partner {
            self.swap_turn();
            self.swap_open(1, window, cx);
        } else if !crossed && kept {
            // The right side keeps what was opened over its folder, so the left one gives that folder back.
            self.swap_undo([true, false], window, cx);
        } else {
            self.swap_end();
        }
    }

    /// The panes are the user's again; the saved pair follows once both show what they last asked for.
    fn swap_end(&mut self) {
        if let Some(swap) = &mut self.dual_focus.swap {
            swap.stage = Stage::Ending;
        }
        self.remember_dual();
    }

    /// Whether the saved session keeps its last whole pair; lets the swap go once nothing it caused is left to settle.
    pub(crate) fn swap_holds(&mut self) -> bool {
        let holds = self.dual_focus.swap.as_ref().is_some_and(|swap| {
            swap.moving() || self.swap_half(swap) || !self.panes.iter().flatten().all(answered)
        });
        if !holds {
            self.dual_focus.swap = None;
        }
        holds
    }

    /// Both panes draw the right one's folder, and it was the swap that put it on the left.
    fn swap_half(&self, swap: &Swap) -> bool {
        self.swap_history(0, swap)
            && self
                .panes
                .iter()
                .flatten()
                .all(|host| same(&host.path, swap.to(0)))
    }

    /// True while `side` still stands on the swap's own navigation, landed or not.
    fn swap_heads(&self, side: usize, swap: &Swap) -> bool {
        self.swap_history(side, swap)
            && self.panes[side]
                .as_ref()
                .is_some_and(|host| same(asked(host), swap.to(side)))
    }

    /// The swap's Back step is still the newest one in the tab it was written to.
    fn swap_history(&self, side: usize, swap: &Swap) -> bool {
        let own = &swap.sides[side];
        self.active_tab_identity(side) == own.stand.tab
            && self.panes[side].as_ref().is_some_and(|host| {
                let History { back, forward } = &host.nav.history;
                forward.is_empty()
                    && back.last() == Some(&own.entry)
                    && back.len() == (own.before.back.len() + 1).min(MAX)
            })
    }

    /// A left pane that moved on since it landed, or had something opened over it, keeps what it shows.
    fn swap_stays(&self, swap: &Swap, cx: &App) -> bool {
        self.swap_heads(0, swap)
            && self
                .swap_stand(0, cx)
                .is_some_and(|stand| !stand.recent && !stand.trash && stand.search.is_none())
    }

    /// Whether the listing `side` asked for landed or failed; None while its answer is out.
    fn swap_landed(&self, side: usize, to: &str) -> Option<bool> {
        let host = self.panes[side].as_ref()?;
        let shown = host.nav.displayed_folder(&host.pane);
        if shown.is_some_and(|here| same(here, to)) {
            return Some(true);
        }
        (host.stopped || !host.pane.busy()).then_some(false)
    }

    fn swap_undo(&mut self, back: [bool; 2], window: &mut Window, cx: &mut Context<Self>) {
        let Some(sides) = self.dual_focus.swap.as_ref().map(|swap| swap.sides.clone()) else {
            return;
        };
        for (side, own) in sides.into_iter().enumerate().rev() {
            if back[side] {
                self.swap_restore(side, own, window, cx);
            }
        }
        self.swap_end();
    }

    /// Opens the folder `side` stood on with the history it had, its cursor included.
    fn swap_restore(
        &mut self,
        side: usize,
        own: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = own.stand.folder;
        // A step would close a Trash opened over a pane that failed, so that pane reloads its folder when asked.
        let trashed = self.panes[side].as_ref().is_some_and(failed)
            && self.swap_stand(side, cx).is_some_and(|stand| stand.trash);
        if !trashed {
            // Owed before the step, which may start a new backend: either request then names the row it returns to.
            if let Some(host) = self.panes[side].as_mut() {
                host.nav.returning = Some(Restore {
                    entry: own.entry,
                    pushed_onto: Stack::Forward,
                    locate: None,
                    total: 0,
                    fetched: false,
                });
            }
            let _ = self.step(side, Step::Open(folder.clone()), window, cx);
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.nav.history = own.before;
        host.nav.returning = None;
        if !host.pane.busy() {
            host.nav.restore = None;
            // A pane that cannot list at all reloads its own folder, never the one it failed to open.
            host.pane.state.target = folder;
        }
    }
}
