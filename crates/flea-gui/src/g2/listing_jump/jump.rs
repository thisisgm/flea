//! Non-filtering fuzzy jump state: live query, backend match set, and n/N cycling.
use super::wire::Answer;
pub use crate::g2::listing_filter::filter::Asked;
use crate::{
    g2::listing_filter::filter::{LineKey, Refused},
    strips::query_input,
};
use flea::ui_logic_listing_filter::{keep, next_match, prev_match};
use std::{cell::RefCell, rc::Rc};

/// Pane operations needed by fuzzy jump while keeping every row visible.
pub trait PaneSeam {
    fn listing(&self) -> usize;
    fn total(&self) -> usize;
    fn cursor(&self) -> Option<usize>;
    fn shown(&self) -> Option<&[usize]>;
    fn jump_to(&mut self, row: usize);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Hold {
    #[default]
    Idle,
    Line,
    Standing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub query: String,
    pub listing: usize,
    pub tested: usize,
    pub rows: Rc<[usize]>,
    pub best: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    Jump { from: Option<usize> },
    Refresh,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    asked: Asked,
    intent: Intent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PendingSteps {
    #[default]
    None,
    Forward(i32),
    Backward(i32),
}

impl PendingSteps {
    fn push(&mut self, forward: bool) {
        let delta = if forward { 1 } else { -1 };
        match self {
            Self::None => {
                *self = if forward {
                    Self::Forward(0)
                } else {
                    Self::Backward(0)
                };
            }
            Self::Forward(offset) | Self::Backward(offset) => {
                *offset = offset.saturating_add(delta);
            }
        }
    }
}

#[derive(Default)]
pub struct Jump {
    pub entry: Rc<RefCell<crate::path::entry::Entry>>,
    query: String,
    hold: Hold,
    next_id: u64,
    asked: Vec<Pending>,
    drawn: Option<Rc<Drawn>>,
    pending_steps: PendingSteps,
}

impl Jump {
    pub(crate) fn sync_entry(&mut self) {
        query_input::follow(&mut self.entry.borrow_mut(), self.typing(), &self.query);
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn typing(&self) -> bool {
        self.hold == Hold::Line
    }

    pub fn standing(&self) -> bool {
        self.hold == Hold::Standing && !self.query.is_empty()
    }

    pub fn up(&self) -> bool {
        self.typing() || !self.query.is_empty()
    }

    pub fn oldest(&self) -> Option<u64> {
        self.asked.first().map(|p| p.asked.id)
    }

    pub fn drawn(&self, listing: usize) -> Option<&Rc<Drawn>> {
        self.drawn
            .as_ref()
            .filter(|d| !self.query.is_empty() && d.listing == listing)
    }

    pub fn matches(&self, listing: usize) -> Option<Rc<[usize]>> {
        self.drawn(listing).map(|d| Rc::clone(&d.rows))
    }

    pub fn start(&mut self) {
        self.hold = Hold::Line;
        self.sync_entry();
    }

    /// Enter commits the strip while keeping match highlights for n/N cycling.
    pub fn commit(&mut self) {
        if self.query.is_empty() {
            self.close();
        } else {
            self.hold = Hold::Standing;
            self.sync_entry();
        }
    }

    /// Leaving typing to navigate or click the list commits the strip and drops any pending cursor move.
    pub fn leave(&mut self) {
        self.cancel_pending_moves();
        self.commit();
    }

    pub fn cancel_pending_moves(&mut self) {
        self.pending_steps = PendingSteps::None;
        for pending in &mut self.asked {
            pending.intent = Intent::Refresh;
        }
    }

    pub fn close(&mut self) {
        self.query.clear();
        self.hold = Hold::Idle;
        self.asked.clear();
        self.drawn = None;
        self.pending_steps = PendingSteps::None;
        self.sync_entry();
    }

    pub fn abandon(&mut self) {
        self.close();
    }

    pub fn renumbered(&mut self, pane: &dyn PaneSeam) -> Option<Asked> {
        (!self.query.is_empty())
            .then(|| self.dispatch_ask(pane, Intent::Refresh))
            .flatten()
    }

    fn dispatch_ask(&mut self, pane: &dyn PaneSeam, intent: Intent) -> Option<Asked> {
        if self.query.is_empty() {
            self.asked.clear();
            self.drawn = None;
            return None;
        }
        self.next_id += 1;
        let req = Asked {
            id: self.next_id,
            query: self.query.clone(),
            listing: pane.listing(),
        };
        self.asked.push(Pending {
            asked: req.clone(),
            intent,
        });
        Some(req)
    }

    pub(crate) fn commit_query(&mut self, generation: u64, pane: &dyn PaneSeam) -> Option<Asked> {
        self.query =
            query_input::settled(&self.entry.borrow(), self.typing(), generation, &self.query)?;
        self.sync_entry();
        self.pending_steps = PendingSteps::None;
        self.dispatch_ask(
            pane,
            Intent::Jump {
                from: pane.cursor(),
            },
        )
    }

    fn apply_entry_edit(
        &mut self,
        pane: &dyn PaneSeam,
        mutate: impl FnOnce(&mut crate::path::entry::Entry),
    ) -> Option<Asked> {
        let generation = {
            let mut entry = self.entry.borrow_mut();
            mutate(&mut entry);
            entry.generation
        };
        self.commit_query(generation, pane)
    }

    pub fn typed(&mut self, text: &str, pane: &dyn PaneSeam) -> Option<Asked> {
        let clean = crate::window::input::clean_dialog_paste(text);
        if clean.is_empty() || self.entry.borrow().marked.is_some() {
            return None;
        }
        self.start();
        self.apply_entry_edit(pane, |entry| entry.replace(None, &clean))
    }

    pub fn backspace(&mut self, pane: &dyn PaneSeam) -> Option<Asked> {
        if !self.typing() {
            self.query.pop()?;
            self.pending_steps = PendingSteps::None;
            return self.dispatch_ask(
                pane,
                Intent::Jump {
                    from: pane.cursor(),
                },
            );
        }
        self.sync_entry();
        self.apply_entry_edit(pane, |entry| entry.erase(false))
    }

    pub fn line_key(&mut self, key: LineKey<'_>, pane: &dyn PaneSeam) -> (bool, Option<Asked>) {
        if self.entry.borrow().marked.is_some() {
            if matches!(key, LineKey::Escape) {
                query_input::cancel_composition(&mut self.entry.borrow_mut(), &self.query);
            }
            return (true, None);
        }
        match key {
            LineKey::Text(t) => (true, self.typed(t, pane)),
            LineKey::Backspace => (true, self.backspace(pane)),
            LineKey::Enter | LineKey::Accept => {
                self.commit();
                (true, None)
            }
            LineKey::Escape => {
                self.close();
                (true, None)
            }
            LineKey::Leaves => {
                self.leave();
                (false, None)
            }
            LineKey::Tab | LineKey::SelectAll | LineKey::Other => (true, None),
        }
    }

    pub fn receive(&mut self, answer: Answer, pane: &mut dyn PaneSeam) -> Result<(), Refused> {
        let pos = self
            .asked
            .iter()
            .position(|p| p.asked.id == answer.id)
            .ok_or(Refused::Stale)?;
        let expected = &self.asked[pos].asked;
        if answer.query != expected.query
            || answer.listing != expected.listing
            || answer.listing != pane.listing()
        {
            return Err(Refused::Stale);
        }
        let intent = self.asked[pos].intent;
        self.asked.drain(..=pos);
        let raw = answer.rows.unwrap_or_default();
        let best_row = answer.best.and_then(|i| raw.get(i).copied());
        let rows: Vec<usize> = match pane.shown() {
            None => raw,
            Some(shown) => keep(&raw, Some(shown)),
        };
        let best = best_row
            .and_then(|r| rows.binary_search(&r).ok())
            .or_else(|| (!rows.is_empty()).then_some(0));
        let target = best.and_then(|i| rows.get(i).copied());
        self.drawn = Some(Rc::new(Drawn {
            query: answer.query,
            listing: answer.listing,
            tested: answer.total,
            rows: Rc::from(rows),
            best,
        }));
        if let Intent::Jump { from } = intent {
            if pane.cursor() == from {
                if let Some(row) = target {
                    pane.jump_to(row);
                    let moved_to = pane.cursor();
                    for pending in &mut self.asked {
                        if let Intent::Jump { from: next_from } = &mut pending.intent
                            && *next_from == from
                        {
                            *next_from = moved_to;
                        }
                    }
                }
            } else {
                self.cancel_pending_moves();
            }
        }
        if self.asked.is_empty() {
            let steps = std::mem::take(&mut self.pending_steps);
            self.apply_steps(steps, pane);
        }
        Ok(())
    }

    pub fn step_match(&mut self, forward: bool, pane: &mut dyn PaneSeam) -> bool {
        let pending_for_query = self
            .asked
            .last()
            .is_some_and(|p| p.asked.query == self.query);
        let has_buffered_steps = self.pending_steps != PendingSteps::None;
        if pending_for_query
            && (self.typing() || self.drawn(pane.listing()).is_none() || has_buffered_steps)
        {
            self.pending_steps.push(forward);
            return true;
        }
        self.cancel_pending_moves();
        let step = if forward {
            PendingSteps::Forward(0)
        } else {
            PendingSteps::Backward(0)
        };
        self.apply_steps(step, pane)
    }

    fn apply_steps(&self, steps: PendingSteps, pane: &mut dyn PaneSeam) -> bool {
        let (forward, offset) = match steps {
            PendingSteps::None => return false,
            PendingSteps::Forward(offset) => (true, offset),
            PendingSteps::Backward(offset) => (false, offset),
        };
        let Some(drawn) = self.drawn(pane.listing()) else {
            return false;
        };
        let first = if forward { next_match } else { prev_match };
        let Some((_, index)) = first(&drawn.rows, pane.cursor()) else {
            return false;
        };
        let next = (index as i64 + i64::from(offset)).rem_euclid(drawn.rows.len() as i64) as usize;
        pane.jump_to(drawn.rows[next]);
        true
    }
}
