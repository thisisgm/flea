//! A chosen provider refreshes under its captured menu before file identity is validated.
use super::join::Senders;
use crate::state::Shell;
use flea::ui_logic_send_share::providers::Role;
use gpui::{Context, Window};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Pending,
    Refreshing,
    Ready,
}

#[derive(Clone)]
pub(super) struct Activation {
    pub side: usize,
    pub id: u64,
    action: String,
    leaf: String,
    role: Role,
    stage: Stage,
}

impl Senders {
    pub(super) fn destination_needed(&self, side: usize) -> bool {
        // Activation validates an existing destination capture; recapture would accept a replacement folder.
        self.destination[side].is_none() || self.activation.as_ref().is_none_or(|a| a.side != side)
    }

    pub(super) fn activation_role(&self, side: usize) -> Option<Role> {
        self.activation
            .as_ref()
            .filter(|a| a.side == side && a.stage == Stage::Refreshing)
            .map(|a| a.role)
    }
}

impl Shell {
    pub(in crate::g2::send_share) fn pane_in_plugin_place(&self, side: usize) -> bool {
        self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref())
            .is_some_and(|backend| backend.plugin_active())
    }

    pub(in crate::g2::send_share) fn provider_query(
        &mut self,
        side: usize,
        id: u64,
        cx: &mut Context<Self>,
    ) {
        if self.pane_in_plugin_place(side) {
            return;
        }
        self.menu.providers.asked[side] = id;
        if self.menu.providers.destination_needed(side) {
            self.menu.providers.destination[side] = None;
        }
        self.menu_send(side, format!("{{\"c\":\"formats\",\"id\":{id}}}"), cx);
    }

    pub(crate) fn provider_before_activation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(capture), Some((action, leaf))) = (&self.menu.captured, &self.menu.pending)
        else {
            return false;
        };
        if self.pane_in_plugin_place(capture.side) {
            return false;
        }
        // Tailscale's row carries its plugin-send action on the stage; LocalSend sends without a refresh.
        let Some(role) =
            crate::g2::plugins::menu::send_role(action).filter(|r| *r != Role::LocalSend)
        else {
            return false;
        };
        let current = self.menu.providers.activation.as_ref().is_some_and(|a| {
            a.side == capture.side && a.id == capture.id && a.action == *action && a.leaf == *leaf
        });
        if !current {
            self.menu.providers.activation = Some(Activation {
                side: capture.side,
                id: capture.id,
                action: action.clone(),
                leaf: leaf.clone(),
                role,
                stage: Stage::Pending,
            });
        }
        self.provider_activation_ready(window, cx);
        self.menu
            .providers
            .activation
            .as_ref()
            .is_none_or(|a| a.stage != Stage::Ready)
    }

    pub(in crate::g2::send_share) fn provider_activation_ready(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(a) = self
            .menu
            .providers
            .activation
            .clone()
            .filter(|a| a.stage != Stage::Ready)
        else {
            return;
        };
        let Some(capture) = self
            .menu
            .captured
            .as_ref()
            .filter(|c| c.side == a.side && c.id == a.id)
        else {
            return;
        };
        if self.menu.pending.as_ref() != Some(&(a.action.clone(), a.leaf.clone())) {
            return;
        }
        if capture.identity != self.menu_identity()
            || (self.menu.from_sheet && !self.menu_opened() && self.focus_side != capture.side)
        {
            self.menu_outcome(
                crate::g2::context_menus::menu::Outcome::Refused("menu.refusal.moved"),
                window,
                cx,
            );
            return;
        }
        let waiting_dest = a.role == Role::Dropbox
            && self.menu.providers.sides[a.side].row_on(Role::Dropbox)
            && !self.menu.providers.account[a.side].path.is_empty()
            && self.menu.providers.destination[a.side].is_none();
        if self.menu.providers.asked[a.side] != 0 || waiting_dest {
            return;
        }
        if a.stage == Stage::Pending {
            if let Some(live) = self.menu.providers.activation.as_mut() {
                live.stage = Stage::Refreshing;
            }
            self.provider_query(a.side, a.id, cx);
            return;
        }
        let sender = &self.menu.providers.sides[a.side];
        if sender.row_on(a.role) {
            let busy = match a.role {
                Role::Tailscale => sender.td_checking,
                Role::Dropbox => sender.db.checking,
                Role::Flux => sender.flux.checking(),
                Role::LocalSend | Role::AirDrop => false,
            };
            if busy {
                return;
            }
        }
        if let Some(live) = self.menu.providers.activation.as_mut() {
            live.stage = Stage::Ready;
        }
        self.activate_menu(window, cx);
    }
}
