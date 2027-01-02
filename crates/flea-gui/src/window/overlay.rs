//! The operations overlay slot: op1's Overlay over the panes under its scrim, built on first open.
use crate::state::Shell;
use flea::ui_logic_status_feedback::messages::Messages;
use gpui::{App, Context, Window};

impl Shell {
    pub(crate) fn jobs_card_at(&self, point: gpui::Point<gpui::Pixels>, cx: &App) -> bool {
        self.overlay.as_ref().is_some_and(|view| {
            let overlay = view.read(cx);
            overlay.jobs_showing(cx)
                && overlay
                    .feedback_paint
                    .get("frame")
                    .is_some_and(|frame| frame.bounds.contains(&point))
        })
    }

    /// An overlay entity can outlive its card, so only a card still showing takes the keyboard from the list.
    pub(crate) fn card_holds_keyboard(&self, cx: &App) -> bool {
        self.modal_card_holds_keyboard(cx) || self.jobs_card_showing(cx)
    }

    /// True when any visible, drawn List header's blocked state lags the live stopped or card state.
    pub(crate) fn header_block_stale(&self, cx: &App) -> bool {
        let card = self.card_holds_keyboard(cx);
        self.panes.iter().enumerate().any(|(side, host)| {
            self.list_header_visible(side)
                && host.as_ref().is_some_and(|host| {
                    !host.search.owner.active() && {
                        let header = &host.list.borrow().header.drawn;
                        header.frames > 0 && header.blocked != (host.stopped || card)
                    }
                })
        })
    }

    /// Every keyboard card that also blocks a wheel; the Jobs card is left to `jobs_card_showing`.
    pub(crate) fn modal_card_holds_keyboard(&self, cx: &App) -> bool {
        self.settings.opened || self.settings.sheet.is_some() || self.pane_card_showing(cx)
    }

    /// Every card esc closes, Settings' own page aside, which keeps its own strip and esc.
    pub(crate) fn escape_card_showing(&self, cx: &App) -> bool {
        self.settings.sheet.is_some() || self.pane_card_showing(cx) || self.quick_look_open(cx)
    }

    pub(crate) fn cancel_covered_input(&mut self, cx: &App) {
        if self.card_holds_keyboard(cx)
            || self.escape_card_showing(cx)
            || self.menu_opened()
            || self.menu.presentation.at.is_some()
            || self.rename.edit.is_some()
        {
            self.cancel_pending_input();
        }
    }

    /// Under a card esc closes, no strip may offer esc dismisses; the card's opening answers what stood there.
    pub(crate) fn sync_card_cover(&mut self, cx: &mut Context<Self>) {
        self.cancel_covered_input(cx);
        let covered = self.escape_card_showing(cx);
        let trash = self.trash.as_ref().map(|host| host.messages.clone());
        let settings = self.settings.messages.clone();
        let footer = self
            .footer(cx)
            .read_with(cx, |footer, _| footer.line.clone());
        for line in [Some(footer), trash, settings].into_iter().flatten() {
            if line.read(cx).messages().covered() != covered {
                line.update(cx, |line, cx| {
                    line.update(cx, |m, now| m.cover(covered, now))
                });
            }
        }
    }

    /// Producers publish through the same service that the footer paints and the IPC readers observe.
    pub fn status_messages<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Messages, u64) -> R,
    ) -> R {
        let covered = self.escape_card_showing(cx);
        self.footer(cx)
            .read_with(cx, |footer, _| footer.line.clone())
            .update(cx, |line, cx| {
                line.update(cx, |messages, now| {
                    // A card can open and a new error can arrive before the next frame.
                    messages.cover(covered, now);
                    change(messages, now)
                })
            })
    }

    /// The keyboard cards that stand over the panes.
    pub(crate) fn pane_card_showing(&self, cx: &App) -> bool {
        self.operations.archive.card_open()
            || self.output_showing(cx)
            || self.permissions_showing(cx)
            || self.network_holds_keyboard(cx)
            || self.rename.bulk.is_some()
            || self.properties.is_some()
            || self.run_card.is_some()
            || self.open_with.is_some()
            || self.plugins.input.is_some()
            || self.unlock_holds_keyboard(cx)
            || self
                .overlay
                .as_ref()
                .is_some_and(|overlay| overlay.read_with(cx, |card, cx| card.modal(cx)))
    }

    /// The non-modal Jobs card occludes its own frame while leaving the surrounding listing usable.
    pub(crate) fn jobs_card_showing(&self, cx: &App) -> bool {
        self.overlay
            .as_ref()
            .is_some_and(|overlay| overlay.read_with(cx, |card, cx| card.jobs_showing(cx)))
    }

    // A folded Jobs card still has a footer entry that can reopen it.
    pub(super) fn retire_closed_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.as_ref().is_some_and(|overlay| {
            let card = overlay.read(cx);
            !card.showing(cx) && !card.model.jobs.visible()
        }) {
            self.overlay = None;
            cx.notify();
        }
    }

    /// Opens the Copy To card on the overlay, building it on the first open; needs no backend reply.
    pub(crate) fn open_overlay_copy_to(
        &mut self,
        moving: bool,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A retained operation session keeps its backend owner when another pane opens a card.
        if self.overlay.as_ref().is_some_and(|overlay| {
            overlay.read_with(cx, |overlay, _| overlay.owner != Some(self.focus_side))
        }) {
            self.close_overlay(window, cx);
        }
        self.copy_to_operation(self.focus_side, 0, moving, path, window, cx);
        self.focus_operation_mount(window, cx);
        if let Some(overlay) = &self.overlay {
            overlay.update(cx, |overlay, cx| overlay.sync_focus(window, cx));
        }
        cx.notify();
    }

    /// A backend that cannot complete again loses only its own activity and operation presentation.
    pub(crate) fn retire_status_owner(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu.launching.retain(|&(owner, _)| owner != side);
        if let Some(footer) = &self.surfaces[0].footer {
            let line = footer.read_with(cx, |footer, _| footer.line.clone());
            line.update(cx, |line, cx| {
                line.update(cx, |messages, now| {
                    messages.set_activity(side as u64, "", 0, false, false, now)
                });
            });
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.read_with(cx, |overlay, _| overlay.owner == Some(side)))
        {
            self.close_overlay(window, cx);
        }
    }

    /// Closes whatever card the overlay shows; the window draws its own frame again.
    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(overlay) = self.overlay.take() {
            overlay.update(cx, |overlay, cx| {
                overlay.model.key(&overlay.catalog, "escape", false);
                overlay.schedule(cx);
                overlay.release_focus(window, cx);
                cx.notify();
            });
        }
        cx.notify();
    }
}
