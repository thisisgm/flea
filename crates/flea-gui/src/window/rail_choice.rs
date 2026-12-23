//! A chosen place row's way to its pane: what outranks it, and when its open hands the keyboard to the list.
use super::*;
use crate::pane::swap::Generation;

/// How often a side was sent to another place, and the search it shows: a query or a tag switch lists no folder.
type Sent = Option<(usize, Generation)>;

impl Shell {
    /// A place row was chosen: an older remote open gives up the keyboard now, an older folder shortcut or Tailnet machine still being checked opens nothing, and Recent outranks that open before its history is read.
    pub(crate) fn place_chosen(&mut self, side: usize, recent: bool) {
        self.drop_rail_network_claim();
        self.user_keys.goto.cancel_side(side);
        if let Some(check) = self.plugins.tailnet_checks.get_mut(side) {
            *check = None;
        }
        if recent && let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) {
            host.pane.moves += 1;
        }
    }

    /// The window left the foreground or focus left the rail: opens asked for before, queued or mounting, still open but move no keyboard.
    pub(crate) fn keep_rail_keyboard(&mut self) {
        self.drop_rail_network_claim();
        if let Some(join) = &self.rail {
            join.ranks.keep_keyboard();
        }
    }

    fn sent(&self, side: usize) -> Sent {
        let pane = &self.panes.get(side)?.as_ref()?.pane;
        Some((pane.moves, pane.swap.session.generation()))
    }

    /// Where each side was last sent, and whether Trash covers it.
    pub(crate) fn pane_moves(&self, cx: &gpui::App) -> [(Sent, bool); 2] {
        [0, 1].map(|side| {
            let trash = self
                .trash
                .as_ref()
                .is_some_and(|trash| trash.side == side && trash.pane.read(cx).view().opened);
            (self.sent(side), trash)
        })
    }

    /// The user's own input ran: a side it moved drops the place rows chosen there earlier, even those still waiting to run.
    pub(crate) fn outrank_places(&mut self, before: [(Sent, bool); 2], cx: &mut Context<Self>) {
        for (side, now) in self.pane_moves(cx).into_iter().enumerate() {
            if now != before[side] {
                self.leave_place(side, cx);
            }
        }
    }

    /// The user sent this side elsewhere. Trash and an empty search list nothing, so a history asked for earlier ends here too.
    pub(crate) fn leave_place(&mut self, side: usize, cx: &mut Context<Self>) {
        if let Some(join) = &self.rail {
            join.ranks.leave_place(side);
        }
        self.cancel_recent_ask(side, cx);
    }

    /// Runs what the user asked for now, never what a reply or a place row's own open does.
    pub(crate) fn as_user_input<R>(
        &mut self,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> R {
        let before = self.pane_moves(cx);
        let result = run(self, cx);
        self.outrank_places(before, cx);
        result
    }

    /// A step the user takes now, never one a reply or a place row's own open takes.
    pub(crate) fn user_step(
        &mut self,
        side: usize,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, crate::navigation::Refusal> {
        self.as_user_input(cx, |shell, cx| shell.step(side, step, window, cx))
    }

    pub(super) fn rail_superseded(&self, request: &Request, cx: &gpui::App) -> bool {
        self.rail
            .as_ref()
            .is_some_and(|join| join.places.read(cx).superseded(request))
    }

    /// Where this side was last sent and which mount was last started; a request that changes either took the side.
    pub(super) fn rail_progress(&self, side: usize, cx: &gpui::App) -> (Sent, Option<u64>) {
        let network = self.rail.as_ref().and_then(|join| join.network.as_ref());
        (
            self.sent(side),
            network.map(|network| network.service.read(cx).mounts.generation),
        )
    }

    pub(super) fn rail_taken(&self, side: usize, choice: Choice, cx: &mut Context<Self>) {
        if let Some(join) = &self.rail {
            join.places
                .update(cx, |producer, _| producer.taken(side, choice));
        }
    }

    /// Whether this choice's open may move the keyboard: the rail still holds it, and nothing since the key press kept it there.
    pub(crate) fn rail_hands_keyboard(
        &self,
        side: usize,
        choice: Choice,
        window: &Window,
        cx: &gpui::App,
    ) -> bool {
        side == self.focus_side
            && self.dual_focus.rail.contains_focused(window, cx)
            && self
                .rail
                .as_ref()
                .is_some_and(|join| join.places.read(cx).hands_keyboard(side, choice))
    }

    /// An accepted open moves the keyboard to the list when its own choice still owns the keyboard.
    pub(crate) fn hand_keyboard_to_list(
        &mut self,
        side: usize,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rail_hands_keyboard(side, choice, window, cx) {
            self.rail_focus(false, cx);
            window.focus(&self.focus, cx);
            self.keyboard.context = flea::keys::Context::Listing;
        }
    }

    /// A local or plugin place row opens through the pane's step; an accepted keyboard open moves the keyboard to the list.
    pub(crate) fn activate_rail_place(
        &mut self,
        side: usize,
        path: String,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.step(side, Step::OpenPlace(path), window, cx);
        // The folder already shown lists nothing, so an older Recent ends here instead.
        if result.is_ok() {
            self.cancel_recent_ask(side, cx);
        }
        if result.is_ok_and(|opened| opened) {
            self.hand_keyboard_to_list(side, choice, window, cx);
        }
    }

    /// A keyboard open of a remote row claims the landing that moves the keyboard to the list; a pointer open claims none.
    pub(crate) fn claim_network_open(
        &mut self,
        side: usize,
        choice: Choice,
        window: &Window,
        cx: &gpui::App,
    ) {
        let keyboard = self.rail_hands_keyboard(side, choice, window, cx);
        if let Some(join) = &mut self.rail {
            join.focus_on_open = keyboard.then_some(OpenClaim::NetworkPending);
            join.focus_choice = choice;
        }
    }
}
