//! The window half of the LocalSend card: effects and discovery wakes.
use crate::{
    g2::send_share::{join::Pipe, seams::Action},
    state::Shell,
};
use flea::ui_logic_send_share::{
    dialogue::{Effect, Phase, SCAN_EVERY},
    localsend,
};
use gpui::{Context, Window};
use std::time::Duration;

impl Shell {
    /// The menu retires and the card takes the job: it opens over `paths` from `side` and looks now.
    pub(crate) fn localsend_open(
        &mut self,
        side: usize,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() || !self.has_backend(side) {
            return;
        }
        self.retire_menu(window, cx);
        let effects = self
            .menu
            .providers
            .localsend
            .model
            .open(side, paths.to_vec());
        cx.notify();
        self.localsend_effects(effects, window, cx);
    }

    pub(crate) fn localsend_showing(&self) -> bool {
        self.menu.providers.localsend.showing()
    }

    /// Run what the card asked for, in the order it asked; its state is already updated by then.
    pub(crate) fn localsend_effects(
        &mut self,
        effects: Vec<Effect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                Effect::Scan => self.localsend_look(window, cx),
                Effect::Send { peer } => self.localsend_send(&peer, window, cx),
                Effect::Cancel { job } => self.localsend_cancel(job, cx),
                Effect::CancelRequest { request } => self.localsend_cancel_request(request),
                Effect::Closed => self.localsend_retire(cx),
            }
        }
    }

    /// Ask discovery once. One CLI run answers and exits, freeing the port for a send.
    pub(super) fn localsend_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (side, sending) = (
            self.menu.providers.localsend.model.side,
            self.menu.providers.localsend.model.phase == Phase::Sending,
        );
        if !self.localsend_showing()
            || sending
            || matches!(
                self.menu.providers.localsend.model.phase,
                Phase::Refused | Phase::Failed
            )
        {
            return;
        }
        if !self.has_backend(side) {
            self.localsend_retire(cx);
            return;
        }
        let backend = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref());
        self.menu.providers.sides[side]
            .scan_localsend_for_card(&Pipe(backend), &self.locale.catalog);
        self.localsend_sync(cx);
        if self.menu.providers.localsend.model.phase != Phase::Refused {
            self.localsend_breathe(window, cx);
        }
    }

    /// Queue the next look while the card stands. Only one wake is ever in flight.
    pub(super) fn localsend_breathe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.localsend_showing()
            || self.menu.providers.localsend.cycle.is_some()
            || self.menu.providers.localsend.model.phase.sending()
            || matches!(
                self.menu.providers.localsend.model.phase,
                Phase::Refused | Phase::Failed
            )
        {
            return;
        }
        let wake = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(SCAN_EVERY))
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.menu.providers.localsend.cycle = None;
                shell.localsend_look(window, cx);
            });
        });
        self.menu.providers.localsend.cycle = Some(wake);
    }

    /// Hand the chosen device the paths the card opened with, and keep its request id for the verdict.
    fn localsend_send(&mut self, peer: &str, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.menu.providers.localsend.model.side;
        let paths = self.menu.providers.localsend.model.paths.clone();
        let backend = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref());
        let waiting = self.menu.providers.sides[side].send_count();
        let actions = self.menu.providers.sides[side].send_localsend(
            &Pipe(backend),
            peer,
            &paths,
            &self.locale.catalog,
        );
        let refused = actions.iter().find_map(|action| match action {
            Action::Say(sentence, true) => Some(sentence.clone()),
            _ => None,
        });
        let request = self.menu.providers.sides[side].send_asked_after(waiting);
        self.provider_actions(side, actions, window, cx);
        match request.filter(|_| refused.is_none()) {
            Some(request) => {
                self.menu.providers.sides[side].mark_card_send(request);
                self.menu.providers.localsend.model.sent(request);
            }
            None => {
                let note =
                    refused.unwrap_or_else(|| self.locale.catalog.tr("send.providers.unfinished"));
                self.menu.providers.localsend.model.stall(note)
            }
        }
        cx.notify();
    }

    pub(super) fn localsend_retire(&mut self, cx: &mut Context<Self>) {
        self.menu.providers.localsend.shut();
        cx.notify();
    }

    /// Put what this side's sender knows about discovery onto the card.
    pub(super) fn localsend_sync(&mut self, cx: &mut Context<Self>) {
        let side = self.menu.providers.localsend.model.side;
        let (checking, answered, refused, peers) = {
            let sender = &self.menu.providers.sides[side];
            let reason = sender.localsend_reason();
            let refused = (sender.localsend_code() != localsend::NO_PEERS && !reason.is_empty())
                .then(|| reason.to_string());
            (
                sender.localsend_checking(),
                sender.localsend_answered(),
                refused,
                sender.localsend_devices(),
            )
        };
        if self
            .menu
            .providers
            .localsend
            .model
            .answer(checking, answered, refused, peers)
        {
            cx.notify();
        }
    }
}
