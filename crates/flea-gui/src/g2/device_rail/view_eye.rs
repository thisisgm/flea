//! The card's eye, as the archive card's: a press held on it shows the typed text until any release.
use super::super::unlock::Phase;
use super::UnlockView;
use gpui::{Context, MouseButton, MouseDownEvent};

impl UnlockView {
    pub(super) fn activation_changed(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            self.hold_eye(false, cx);
        }
        cx.notify();
    }

    /// A left press inside the eye's painted bounds holds it, read at capture as the archive card reads its eyes.
    pub(super) fn eye_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let on_eye = self
            .probes
            .eye
            .get()
            .is_some_and(|eye| eye.contains(&event.position));
        if event.button == MouseButton::Left && on_eye {
            self.hold_eye(true, cx);
        }
    }

    /// Holds or lets go of the eye; nothing is shown while the card is closed or its secret is with the child.
    pub fn hold_eye(&mut self, held: bool, cx: &mut Context<Self>) {
        let Some(card) = self.host.card.as_mut() else {
            return;
        };
        let held = held && card.opened && card.phase != Phase::Unlocking;
        if card.field.revealed != held {
            card.field.revealed = held;
            self.refresh(cx);
        }
    }

    /// Once nothing is shown, the shaped line drops its copy of the text it last drew, after a release, Unlock or Close.
    pub(super) fn forget_shown(&mut self) {
        let shown = self
            .host
            .card
            .as_ref()
            .is_some_and(|card| card.opened && card.field.revealed);
        if self.drawn.borrow().revealed && !shown {
            self.drawn.take();
        }
    }
}
