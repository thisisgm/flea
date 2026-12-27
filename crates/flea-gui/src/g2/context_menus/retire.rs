use crate::state::Shell;
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn retire_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The palette's undrawn menu never took the keyboard, so it gives none back.
        let kept = self.palette_menu_held(cx).then_some(self.keyboard.context);
        self.strip.menu = None;
        self.menu.text = None;
        self.cancel_plugin_input(cx);
        self.menu.tags.retire();
        let place = self.menu.place.take().is_some();
        let rail = self.menu.rail.take().is_some();
        if place || rail {
            self.rail_menu_hold(false, cx);
        }
        self.providers_menu_closed();
        self.menu.menu.borrow_mut().close();
        self.menu.presentation.cancel();
        self.menu.flyout = None;
        self.menu.flyout_kept = None;
        self.menu.header = false;
        self.menu.tags_reading = false;
        self.menu.zip_waiting = false;
        self.menu.pending = None;
        self.menu.paste = None;
        self.menu.from_sheet = false;
        self.menu.external = None;
        self.menu.activating = false;
        self.menu.reading = false;
        if let Some(capture) = self.menu.captured.take() {
            self.menu.zip[capture.side].clear_pending();
            if !capture.background {
                self.menu_send(
                    capture.side,
                    format!(
                        "{{\"c\":\"menuaction\",\"op\":\"close\",\"id\":{}}}",
                        capture.id
                    ),
                    cx,
                );
            }
            self.free_menu_gate(capture.side, window, cx);
        }
        self.keyboard.context = flea::keys::Context::Listing;
        self.keyboard.disarm();
        // A menu on the open Trash browser returns to that browser's keys.
        if rail && self.trash_opened(cx) {
            window.focus(&self.overlay_return_focus(cx), cx);
            self.keyboard.context = flea::keys::Context::Listing;
        } else if place || rail {
            window.focus(&self.dual_focus.rail, cx);
            self.keyboard.context = flea::keys::Context::Rail;
        } else if let Some(context) = kept {
            self.keyboard.context = context;
        }
        cx.notify();
    }
}
