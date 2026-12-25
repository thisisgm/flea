//! The keys the LocalSend card answers. It holds the keyboard whole: nothing reaches a pane behind it.
use crate::state::Shell;
use gpui::{Context, KeyDownEvent, Window};

impl Shell {
    /// True when the card took the key. Escape leaves at any point, and ends a transfer still out.
    pub(crate) fn localsend_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.localsend_showing() {
            return false;
        }
        // A held Enter or Space would otherwise start a second send behind the first.
        if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
            return true;
        }
        let effects = match event.keystroke.key.as_str() {
            "escape" => self.menu.providers.localsend.model.leave(),
            "enter" => self.menu.providers.localsend.model.confirm(),
            "up" | "down" => {
                let step = if event.keystroke.key == "up" { -1 } else { 1 };
                if self.menu.providers.localsend.model.move_cursor(step) {
                    cx.notify();
                }
                return true;
            }
            // Typed keys belong to the card too, so none of them hunts a file in the pane behind it.
            _ => return true,
        };
        self.localsend_effects(effects, window, cx);
        cx.notify();
        true
    }
}
