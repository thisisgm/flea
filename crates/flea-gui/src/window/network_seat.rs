//! Where a network open was asked from, so a reply its pane has since moved on from opens nothing and takes no keyboard.
use super::*;
use crate::pane::swap::Generation;

/// The pane a request came from: its side, that pane's own list and what it was showing, so a reply never lands on a pane opened later in its place.
pub(super) struct Origin {
    pub(super) token: u64,
    pub(super) side: usize,
    pub(super) list: Weak<RefCell<ListState>>,
    seat: Option<Seat>,
}

/// The tab a pane shows, the places it was sent to and its search; a re-read of the same folder changes none of them.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Seat {
    tab: Option<u64>,
    moves: usize,
    search: Generation,
}

impl Shell {
    fn network_seat(&self, side: usize) -> Option<Seat> {
        let pane = &self.panes.get(side)?.as_ref()?.pane;
        Some(Seat {
            tab: self.active_tab_identity(side),
            moves: pane.moves,
            search: pane.swap.session.generation(),
        })
    }

    /// A new token for the pane on this side; the eight newest stay answerable.
    pub(crate) fn network_origin(&mut self, side: usize) -> u64 {
        let list = self.panes[side]
            .as_ref()
            .map(|host| Rc::downgrade(&host.list))
            .unwrap_or_default();
        let seat = self.network_seat(side);
        let Some(network) = self.network() else {
            return 0;
        };
        network.next_origin += 1;
        let token = network.next_origin;
        network.origins.push(Origin {
            token,
            side,
            list,
            seat,
        });
        if network.origins.len() > 8 {
            network.origins.remove(0);
        }
        token
    }

    /// The side a token may still navigate: its pane shows the same tab and was sent nowhere else since the request.
    pub(super) fn network_open_side(&self, token: u64) -> Option<usize> {
        let side = self.network_side(token)?;
        let network = self.rail.as_ref()?.network.as_ref()?;
        let origin = network
            .origins
            .iter()
            .find(|origin| origin.token == token)?;
        (origin.seat == self.network_seat(side)).then_some(side)
    }

    /// Whether this pane still waits for the open that asked at `token`, when `generation` was the last mount started.
    pub(in crate::window) fn network_awaits(
        &self,
        token: u64,
        generation: u64,
        cx: &gpui::App,
    ) -> bool {
        let Some(side) = self.network_open_side(token) else {
            return false;
        };
        let network = self.rail.as_ref().and_then(|join| join.network.as_ref());
        network.is_some_and(|network| {
            let newest = network.origins.iter().rfind(|origin| origin.side == side);
            // A later ask in this pane outranks the token once it has started a mount; the other pane's never does.
            newest.is_some_and(|origin| origin.token == token)
                || network.service.read(cx).mounts.generation == generation
        })
    }

    /// Submitting the card or choosing a share asks again from what the pane shows now.
    pub(super) fn network_reseat(&mut self, token: u64) {
        let Some(side) = self.network_origin_side(token) else {
            return;
        };
        let seat = self.network_seat(side);
        if let Some(network) = self.network()
            && let Some(origin) = network
                .origins
                .iter_mut()
                .find(|origin| origin.token == token)
        {
            origin.seat = seat;
        }
    }

    /// Opens a share's folder, mounted before or just now; the folder already shown lists nothing, so an older Recent ends here instead.
    pub(super) fn open_network_place(
        &mut self,
        side: usize,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let opened = self.open_rail_place(side, path, window, cx);
        if opened {
            self.cancel_recent_ask(side, cx);
        }
        opened
    }

    /// A reply's own navigation is not the user's, so the opens still waiting on this pane stay answerable.
    pub(crate) fn network_landing<R>(
        &mut self,
        side: usize,
        land: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let before = self.network_seat(side);
        let landed = land(self);
        let after = self.network_seat(side);
        if let Some(network) = self.network() {
            for origin in &mut network.origins {
                if origin.side == side && origin.seat == before {
                    origin.seat = after;
                }
            }
        }
        landed
    }
}
