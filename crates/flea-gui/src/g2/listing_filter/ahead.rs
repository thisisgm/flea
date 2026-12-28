//! The standing query asked against a numbering the pane holds but has not committed, so a re-read lands already filtered.
use super::{Answer, Asked, Drawn, Filter, Refused};
use std::rc::Rc;

/// One request ahead of the pane's numbering and what came of it.
#[derive(Clone, Debug)]
pub(super) enum Ahead {
    /// Asked; its answer is still out.
    Out(Asked),
    /// Answered; the rows wait for their numbering to commit.
    In(Rc<Drawn>),
    /// Refused or broken; the numbering commits without it and the query asks again.
    Refused(Asked),
}

impl Ahead {
    fn names(&self, listing: usize, query: &str) -> bool {
        match self {
            Self::Out(asked) | Self::Refused(asked) => {
                asked.listing == listing && asked.query == query
            }
            Self::In(drawn) => drawn.listing == listing && drawn.query == query,
        }
    }
}

impl Filter {
    /// Asks the standing query against `listing`, a numbering the pane holds ready; None when nothing stands or it was asked.
    pub fn ask_ahead(&mut self, listing: usize) -> Option<Asked> {
        if self.query.is_empty()
            || self
                .ahead
                .as_ref()
                .is_some_and(|ahead| ahead.names(listing, &self.query))
        {
            return None;
        }
        self.next_id += 1;
        let asked = Asked {
            id: self.next_id,
            query: self.query.clone(),
            listing,
        };
        self.asked.push(asked.clone());
        self.ahead = Some(Ahead::Out(asked.clone()));
        Some(asked)
    }

    /// The numbering whose answer to the standing query is settled, landed or refused, so the pane may commit it.
    pub fn ahead_settled(&self) -> Option<usize> {
        match self.ahead.as_ref()? {
            Ahead::Out(_) => None,
            Ahead::In(drawn) => (drawn.query == self.query).then_some(drawn.listing),
            Ahead::Refused(asked) => (asked.query == self.query).then_some(asked.listing),
        }
    }

    pub(crate) fn ahead_drawn(&self, listing: usize) -> Option<&Drawn> {
        match self.ahead.as_ref()? {
            Ahead::In(drawn) if drawn.listing == listing && drawn.query == self.query => {
                Some(drawn)
            }
            _ => None,
        }
    }

    pub(crate) fn retry_ahead(&mut self, listing: usize) -> Option<Asked> {
        if matches!(self.ahead, Some(Ahead::Refused(_))) {
            self.ahead = None;
        }
        self.ask_ahead(listing)
    }

    pub(crate) fn discard_ahead(&mut self) {
        if let Some(Ahead::Out(asked)) = self.ahead.take() {
            self.asked.retain(|out| out.id != asked.id);
        }
    }

    /// A broken answer cannot be matched to its request, so the one ahead is given up and the pane commits without it.
    pub fn refuse_ahead(&mut self) {
        if let Some(Ahead::Out(asked)) = self.ahead.take() {
            self.asked.retain(|out| out.id != asked.id);
            self.ahead = Some(Ahead::Refused(asked));
        }
    }

    pub(super) fn is_ahead(&self, id: u64) -> bool {
        matches!(&self.ahead, Some(Ahead::Out(asked)) if asked.id == id)
    }

    /// The answer to the request ahead: kept whole for its numbering, or refused so that numbering commits and asks again.
    pub(super) fn receive_ahead(&mut self, at: usize, answer: Answer) -> Result<(), Refused> {
        let asked = self.asked[at].clone();
        self.asked.drain(..=at);
        if answer.query != asked.query || answer.listing != asked.listing {
            self.ahead = Some(Ahead::Refused(asked));
            return Err(Refused::Stale);
        }
        self.ahead = Some(Ahead::In(Rc::new(Drawn::of(answer))));
        Ok(())
    }

    /// The answer in hand for the numbering just committed, taken once; any other request ahead is dropped.
    pub(super) fn ahead_for(&mut self, listing: usize) -> Option<Rc<Drawn>> {
        match self.ahead.take()? {
            Ahead::In(drawn) if drawn.listing == listing && drawn.query == self.query => {
                Some(drawn)
            }
            _ => None,
        }
    }
}
