//! The order of the user's place choices on each side: which requests a newer choice outranks, and which one still owns the keyboard.
use super::*;

/// One choice of a place row: its order on its side, and whether a key made it. A request that is no choice carries the newest order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub id: u64,
    pub keyboard: bool,
}

/// A place row was chosen on this side; sent as the input runs, so it reaches the shell before any later service reply.
pub(crate) struct PlaceChosen {
    pub(crate) side: usize,
    pub(crate) recent: bool,
}

impl EventEmitter<PlaceChosen> for Producer {}

/// One side's marks. Each only rises, so a request is judged by comparing its own numbers when it is delivered.
#[derive(Clone, Copy, Default)]
struct Marks {
    /// The newest choice made, or what the user did after it that keeps the keyboard where it is.
    newest: u64,
    /// The newest choice that took the side: Recent when it is chosen, any other row when it moves the pane or starts a mount, a tab switch, and the user's own navigation.
    taken: u64,
    /// The newest choice when the side last showed another tab; a history asked for before it no longer opens.
    tab: u64,
    /// A history asked for by this request id or an earlier one no longer opens.
    withdrawn: u64,
}

/// Both sides' marks, shared with the window so what ends a choice is marked as it happens, not at the next draw.
#[derive(Clone, Default)]
pub(crate) struct Ranks(Rc<RefCell<[Marks; 2]>>);

impl Ranks {
    /// The keyboard walked the rail or left it: every open asked for so far still opens, and none moves the keyboard.
    pub(crate) fn keep_keyboard(&self) {
        for marks in self.0.borrow_mut().iter_mut() {
            marks.newest += 1;
        }
    }

    /// The user sent this side somewhere else: a place asked for before that opens nothing here.
    pub(crate) fn leave_place(&self, side: usize) {
        let marks = &mut self.0.borrow_mut()[side];
        marks.newest += 1;
        marks.taken = marks.newest;
    }

    /// This side shows another tab: a place asked for in the tab it left opens nothing here.
    pub(crate) fn leave_tab(&self, side: usize) {
        self.leave_place(side);
        let marks = &mut self.0.borrow_mut()[side];
        marks.tab = marks.newest;
    }
}

impl Producer {
    pub(super) fn request(&mut self, event: Event) -> Request {
        self.request_id += 1;
        Request {
            side: self.side,
            id: self.request_id,
            choice: self.choice(),
            event,
        }
    }

    pub(super) fn queue(&mut self, event: Event) {
        let request = self.request(event);
        self.events.borrow_mut().push(request);
    }

    /// The user chose a place row on the current side.
    pub(super) fn choose(&mut self, recent: bool, cx: &mut Context<Self>) {
        let side = self.side;
        {
            let marks = &mut self.ranks.0.borrow_mut()[side];
            marks.newest += 1;
            if recent {
                marks.taken = marks.newest;
            }
        }
        cx.emit(PlaceChosen { side, recent });
    }

    /// The newest choice on the current side, with the input that is acting now.
    pub(super) fn choice(&self) -> Choice {
        Choice {
            id: self.ranks.0.borrow()[self.side].newest,
            keyboard: !self.model.borrow().pointer_focus,
        }
    }

    /// The request of this choice took its side, so an older place request there opens nothing.
    pub(crate) fn taken(&mut self, side: usize, choice: Choice) {
        let marks = &mut self.ranks.0.borrow_mut()[side];
        marks.taken = marks.taken.max(choice.id);
    }

    /// Whether something newer on its side already outranks this request; a row that can only say why it is locked keeps its say.
    pub(crate) fn superseded(&self, request: &Request) -> bool {
        let marks = self.ranks.0.borrow()[request.side];
        match &request.event {
            Event::Recent(_) => request.id <= marks.withdrawn || request.choice.id < marks.tab,
            Event::Activate(entry) if entry.cannot_unlock => false,
            Event::Open(_) | Event::Trash | Event::Activate(_) => request.choice.id < marks.taken,
            _ => false,
        }
    }

    /// An accepted open moves the keyboard only for a key press that nothing followed: no newer choice, no walk or loss of focus, no other tab and no pointer.
    pub(crate) fn hands_keyboard(&self, side: usize, choice: Choice) -> bool {
        choice.keyboard
            && choice.id == self.ranks.0.borrow()[side].newest
            && !self.model.borrow().pointer_focus
    }

    /// A navigation on this side withdraws every history asked for before it, still out or already queued.
    pub fn cancel_recent(&mut self, side: usize) {
        self.ranks.0.borrow_mut()[side].withdrawn = self.request_id;
        self.recent_pending.take_if(|ticket| ticket.side == side);
    }

    /// Whether a history that came still waits for the next draw.
    #[cfg(test)]
    pub(crate) fn recent_queued(&self) -> bool {
        let events = self.events.borrow();
        events
            .iter()
            .any(|request| matches!(request.event, Event::Recent(_)))
    }
}
