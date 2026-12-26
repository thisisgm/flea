//! The keys that name a Dual pane: focus the one drawn on the left or the right, and open this pane's folder in the other one.
use super::swap::{failed, over, resting, same};
use crate::{
    state::Shell,
    window::{navigate::Step, startup::View, user_keys::Bound},
};
use gpui::{Context, KeyDownEvent, Window};

pub(crate) fn focuses_pane(action: &str) -> bool {
    matches!(action, "focusLeftPane" | "focusRightPane")
}

impl Shell {
    /// The pane a key names while the sidebar, the path bar or the tab strip has the keyboard.
    pub(crate) fn pane_focus_key(
        &self,
        event: &KeyDownEvent,
        window: &Window,
    ) -> Option<&'static str> {
        let action = match self.window_shortcut(event, window) {
            "" => match self.user_key(self.key_preset(), event, window.modifiers()) {
                Some(Bound::Builtin(action)) => action,
                _ => return None,
            },
            action => action,
        };
        (self.view == View::Dual && focuses_pane(action)).then_some(action)
    }

    /// Quiet outside Dual; the pane that already has the keyboard keeps it.
    pub(crate) fn focus_drawn_pane(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view != View::Dual {
            return;
        }
        // A right-to-left window draws the first pane on the right.
        let side = usize::from((action == "focusRightPane") != window.layout_mirrored());
        self.keyboard.disarm();
        self.focus_pane(side, cx);
        self.enter_list_stop(false, window, cx);
        self.keep_rail_keyboard();
    }

    /// Ctrl+Left and Ctrl+Right close and open in place outside Dual, also where the other-pane action took them.
    pub(crate) fn single_pane_action(
        &self,
        action: &'static str,
        event: &KeyDownEvent,
        window: &Window,
    ) -> &'static str {
        if action != "openInOtherPane" || self.view == View::Dual {
            return action;
        }
        let context = flea::keys::Context::Listing;
        let (held, mirrored) = (window.modifiers(), window.layout_mirrored());
        match self
            .keyboard
            .lookup("default", context, event, held, mirrored)
            .action()
        {
            before @ ("openInPlace" | "closeInPlace") => before,
            _ => action,
        }
    }

    /// Quiet outside Dual and where the other pane already lists this pane's folder.
    pub(crate) fn open_in_other_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view != View::Dual {
            return;
        }
        let other = 1 - self.focus_side;
        let (Some(here), Some(there)) = (&self.panes[self.focus_side], &self.panes[other]) else {
            return;
        };
        let folder = resting(here).to_owned();
        let covered = self.slots.covers[other].is_some() || self.flash_covers(other);
        let shown = !covered && !over(there) && !failed(there) && same(resting(there), &folder);
        if !folder.is_empty() && !shown {
            let _ = self.user_step(other, Step::Open(folder), window, cx);
        }
    }
}
