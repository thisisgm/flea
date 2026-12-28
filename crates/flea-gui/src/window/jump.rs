//! Production pane owner for issue 329's non-filtering fuzzy jump bar and match cycling.
use crate::{
    g2::{
        listing_filter::{
            keys::Classified,
            strip::{StripInput, StripState},
            StripView,
        },
        listing_jump::{
            input::JumpInput,
            jump::{Asked, Jump, PaneSeam},
            present,
            wire::{self, Line},
        },
    },
    list::pane::Pane,
    state::Shell,
};
use gpui::{AppContext, Context, Entity, KeyDownEvent, Window};
use std::{cell::RefCell, rc::Rc};

#[path = "jump_input.rs"]
mod input;

#[cfg(test)]
#[path = "jump_regression_tests.rs"]
mod regression_tests;
#[cfg(test)]
#[path = "jump_search_tests.rs"]
mod search_tests;
#[cfg(test)]
#[path = "jump_tests.rs"]
mod tests;

pub(crate) struct Runtime {
    pub owner: Jump,
    pub strip: Rc<RefCell<StripState>>,
    view: Option<Entity<StripView>>,
    input_generation: Option<u64>,
}

impl Runtime {
    pub fn new(face: crate::list::Typeface) -> Self {
        Self {
            owner: Jump::default(),
            strip: Rc::new(RefCell::new(StripState::new(face))),
            view: None,
            input_generation: None,
        }
    }

    pub fn matches(&self, listing: usize) -> Option<Rc<[usize]>> {
        self.owner.matches(listing)
    }

    pub fn close(&mut self) {
        self.owner.close();
        self.strip.borrow_mut().input = None;
        self.input_generation = None;
    }
}

struct Seam<'a> {
    pane: &'a mut Pane,
    selected: &'a mut Vec<usize>,
    input: &'a mut crate::input::PaneInput,
    shown: Option<&'a [usize]>,
    grid: Option<&'a mut crate::grid::host::GridHost>,
}

impl PaneSeam for Seam<'_> {
    fn listing(&self) -> usize {
        self.pane.held.listing
    }
    fn total(&self) -> usize {
        self.pane.held.total
    }
    fn cursor(&self) -> Option<usize> {
        (self.pane.held.total > 0).then_some(self.pane.cursor)
    }
    fn shown(&self) -> Option<&[usize]> {
        self.shown
    }
    fn jump_to(&mut self, row: usize) {
        self.pane.cursor = row;
        let view = match self.shown {
            Some(shown) => flea::ui_logic_listing_filter::view_of(Some(shown), row),
            None => Some(row),
        };
        if let Some(view) = view {
            self.pane.reveal_view(view);
        }
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.refollow();
        }
        // Preserve explicit multi-selection; only a lone cursor-following mark moves with cursor.
        self.input.selection.follow(self.selected, row);
        self.input.keyboard();
    }
}

impl crate::window::pane::PaneHost {
    pub(crate) fn highlight_query(&self) -> &str {
        if !self.pane.state.search && self.jump.owner.drawn(self.pane.held.listing).is_some() {
            self.jump.owner.query()
        } else if !self.pane.state.search && self.filter.shown.is_some() {
            self.filter.owner.query()
        } else {
            &self.pane.state.query
        }
    }

    /// Folder navigation clears jump state; same-folder re-reads or sorts re-ask the standing query.
    pub(crate) fn jump_follow(&mut self, before: &str) {
        let shown = self.filter.shown.clone();
        let asked = if before != self.pane.path() {
            self.jump.close();
            None
        } else {
            let seam = Seam {
                pane: &mut self.pane,
                selected: &mut self.selected,
                input: &mut self.input,
                shown: shown.as_deref(),
                grid: self.grid.as_mut(),
            };
            self.jump.owner.renumbered(&seam)
        };
        if let (Some(asked), Some(backend)) = (asked, &self.backend) {
            let _ = backend.line(wire::request(asked.id, &asked.query).trim_end().to_owned());
        }
    }
}

impl Shell {
    pub(crate) fn listing_query_line(
        &mut self,
        side: usize,
        line: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.filter_line(side, line, cx) {
            self.filter_answered(side, window, cx);
            return true;
        }
        self.jump_line(side, line, cx)
    }

    /// Apply one mutation to a pane's fuzzy jump state, send any backend request, and refresh the strip.
    pub(crate) fn jump_update(
        &mut self,
        side: usize,
        change: impl FnOnce(&mut Jump, &mut dyn PaneSeam) -> Option<Asked>,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        let shown = host.filter.shown.clone();
        let asked = change(
            &mut host.jump.owner,
            &mut Seam {
                pane: &mut host.pane,
                selected: &mut host.selected,
                input: &mut host.input,
                shown: shown.as_deref(),
                grid: host.grid.as_mut(),
            },
        );
        if let (Some(asked), Some(backend)) = (asked, &host.backend)
            && let Err(error) =
                backend.line(wire::request(asked.id, &asked.query).trim_end().to_owned())
        {
            host.stopped = true;
            host.record_error(error, &self.locale);
        }
        self.jump_refresh(side, cx);
        cx.notify();
    }

    /// Mount or update the jump strip, or restore any pinned filter strip when jump closes.
    pub(crate) fn jump_refresh(&mut self, side: usize, cx: &mut Context<Self>) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        let listing = host.pane.held.listing;
        let cursor = (host.pane.held.total > 0).then_some(host.pane.cursor);
        host.jump.owner.sync_entry();
        if !host.jump.owner.up() {
            host.jump.close();
            self.filter_refresh(side, cx);
            return;
        }
        let owner = &host.jump.owner;
        let mut strip = host.jump.strip.borrow_mut();
        let mut text = present::strip(owner, listing, cursor, &self.locale.catalog);
        let entry = owner.entry.borrow();
        if owner.typing() {
            text.query = entry.text.clone().into();
        }
        let changed = text != strip.text || entry.session() != host.jump.input_generation;
        if changed {
            strip.text = text;
        }
        let session = entry.session();
        drop(entry);
        match session {
            Some(gen_id) if host.jump.input_generation != Some(gen_id) => {
                let adapter = JumpInput::new(
                    cx.weak_entity(),
                    side,
                    gen_id,
                    owner.entry.clone(),
                    strip.query.line.clone(),
                    strip.query.bounds.clone(),
                );
                strip.input = Some(StripInput::Jump(cx.new(|_| adapter)));
                host.jump.input_generation = Some(gen_id);
            }
            None => {
                strip.input = None;
                host.jump.input_generation = None;
            }
            _ => {}
        }
        self.slots.strip_heights[side] = strip.height();
        drop(strip);
        let view = host
            .jump
            .view
            .get_or_insert_with(|| {
                let state = Rc::clone(&host.jump.strip);
                let owner = Some(crate::accessibility::PaneOwner::new(side, cx));
                cx.new(|_| StripView { state, owner })
            })
            .clone();
        if changed {
            view.update(cx, |_, cx| cx.notify());
        }
        self.slots.strips[side] = Some(view.into());
    }

    /// Keep the compact `3 / 14` counter synchronized when cursor movement lands on or leaves a match.
    pub(crate) fn sync_jump_counters(&mut self, cx: &mut Context<Self>) {
        for side in 0..2 {
            let needs = self.panes[side].as_ref().is_some_and(|host| {
                if !host.jump.owner.up() {
                    return false;
                }
                let cursor = (host.pane.held.total > 0).then_some(host.pane.cursor);
                let summary = present::summary(
                    &host.jump.owner,
                    host.pane.held.listing,
                    cursor,
                    &self.locale.catalog,
                );
                host.jump.strip.borrow().text.summary.as_ref() != summary
            });
            if needs {
                self.jump_refresh(side, cx);
            }
        }
    }

    /// Clicking the listing commits jump typing and drops any pending cursor move while keeping highlights for n/N cycling.
    pub(crate) fn commit_jump_typing(&mut self, side: usize, cx: &mut Context<Self>) {
        if self.panes[side]
            .as_ref()
            .is_some_and(|host| host.jump.owner.typing())
        {
            self.jump_update(
                side,
                |jump, _| {
                    jump.leave();
                    None
                },
                cx,
            );
        } else if let Some(host) = self.panes[side].as_mut() {
            host.jump.owner.cancel_pending_moves();
        }
    }

    pub(crate) fn close_jump_if_up(&mut self, side: usize, cx: &mut Context<Self>) {
        if self.panes[side]
            .as_ref()
            .is_some_and(|host| host.jump.owner.up())
        {
            self.jump_update(
                side,
                |jump, _| {
                    jump.close();
                    None
                },
                cx,
            );
        }
    }

    pub(crate) fn jump_clear_pressed(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input_blocked(cx) {
            return;
        }
        self.jump_update(
            side,
            |jump, _| {
                jump.close();
                None
            },
            cx,
        );
        self.focus_pane(side, cx);
        window.focus(&self.focus, cx);
    }

    pub(crate) fn jump_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(action, "jumpTo" | "nextJumpMatch" | "prevJumpMatch") {
            return false;
        }
        if self.input_blocked(cx) {
            return false;
        }
        let side = self.focus_side;
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        if host.search.owner.active() || host.pane.state.search {
            return false;
        }
        match action {
            "jumpTo" => {
                if host.pane.busy() || host.stopped {
                    return true;
                }
                // Close an unpinned filter so all rows stay visible; keep a pinned filter intact.
                if host.filter.owner.up() && !host.filter.owner.pinned() {
                    self.filter_update(
                        side,
                        |filter, pane| {
                            filter.close(pane);
                            None
                        },
                        cx,
                    );
                }
                if let Some(host) = self.panes[side].as_mut() {
                    host.cancel_pending_input();
                }
                self.user_keys.goto.cancel();
                self.jump_update(
                    side,
                    |jump, _| {
                        jump.start();
                        None
                    },
                    cx,
                );
                window.focus(&self.focus, cx);
                true
            }
            "nextJumpMatch" | "prevJumpMatch" => {
                if !host.jump.owner.standing() {
                    return false;
                }
                let forward = action == "nextJumpMatch";
                self.jump_update(
                    side,
                    |jump, pane| {
                        jump.step_match(forward, pane);
                        None
                    },
                    cx,
                );
                true
            }
            _ => false,
        }
    }
}
