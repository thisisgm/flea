//! Trash owns one raw arm key per press and returns all other native keys through the shipped table.
use super::presentation::Stage;
use crate::{
    state::Shell,
    window::{
        dispatch::Order,
        input::{event_input, ActionEvent},
    },
};
use flea::keys::{self, Context as KeyContext, Match};
use gpui::{Context, KeyDownEvent, Window};

impl Shell {
    /// A successful journal receipt re-reads Trash even when its watch sends no notice.
    pub(crate) fn trash_journal_finished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.trash.as_ref().map(|host| host.pane.clone()) {
            pane.update(cx, |pane, cx| {
                pane.heard(super::monitor::Heard::Changed, cx)
            });
            self.flush_trash(window, cx);
        }
    }

    /// The pane changed on its own. Closed while still presented, it was its strip's back button, which is the user leaving this side's place.
    pub(super) fn trash_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = self.trash.as_ref().filter(|host| {
            host.presentation.stage != Stage::Closed && !host.pane.read(cx).view().opened
        });
        if let Some(side) = left.map(|host| host.side) {
            self.leave_place(side, cx);
        }
        self.flush_trash(window, cx);
    }

    /// Enter Trash at the first live strip action going forward, or the list going back.
    pub(crate) fn enter_list_stop(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.overlay_return_focus(cx), cx);
        let Some(pane) = self
            .trash
            .as_ref()
            .filter(|host| host.side == self.focus_side && host.pane.read(cx).view().opened)
            .map(|host| host.pane.clone())
        else {
            return;
        };
        pane.update(cx, |pane, cx| {
            if forward && pane.restore_available() {
                pane.focus_restore(cx);
            } else {
                pane.focus_strip(forward, cx);
            }
        });
        self.flush_trash(window, cx);
    }

    /// Tab past the list or Shift+Tab past the strip continues the window's ring.
    pub(super) fn trash_leave(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view == crate::window::startup::View::Dual {
            self.dual_walk(self.focus_side, forward, window, cx);
        } else {
            self.ring_step("list", forward, window, cx);
        }
    }

    /// Resolved Escape, including IPC, uses the same Trash owner as a native key.
    pub(crate) fn trash_escape(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if action != "escape" || self.keyboard.context != KeyContext::Listing {
            return false;
        }
        let Some(pane) = self
            .trash
            .as_ref()
            .filter(|host| host.side == self.focus_side && host.pane.read(cx).view().opened)
            .map(|host| host.pane.clone())
        else {
            return false;
        };
        pane.update(cx, |pane, cx| pane.action("escape", false, cx));
        self.flush_trash(window, cx);
        true
    }

    pub(crate) fn trash_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.trash_opened(cx) {
            return false;
        }
        if self
            .trash
            .as_ref()
            .is_some_and(|host| host.side != self.focus_side)
        {
            return false;
        }
        if let Some(overlay) = self
            .overlay
            .clone()
            .filter(|overlay| overlay.read(cx).model.open())
        {
            overlay.update(cx, |overlay, cx| overlay.key(event, window, cx));
            return true;
        }
        // Trash's own menu is walked below; any other one takes its keys before the rows.
        if self.any_menu_active() {
            return false;
        }
        let host = self.trash.as_ref().expect("opened");
        let pane = host.pane.clone();
        let menu_open = host.menu.borrow().opened();
        if !menu_open && !pane.read(cx).focus.contains_focused(window, cx) {
            // The window's own handle is the list stop, and on the side Trash covers that list is Trash's.
            if !self.focus.is_focused(window) {
                return false;
            }
            let focus = pane.read(cx).focus.clone();
            window.focus(&focus, cx);
        }
        let preset = self
            .launch
            .settings
            .data
            .get("keys")
            .and_then(flea::jsondoc::Json::as_str)
            .unwrap_or("default");
        let input = event_input(event, window.modifiers());
        let action = if input.modifiers == 0 && input.key.eq_ignore_ascii_case("backspace") {
            Some("parent")
        } else if input.modifiers == 0 && input.key.eq_ignore_ascii_case("f5") {
            Some("reload")
        } else if !menu_open
            && input.modifiers == 0
            && matches!(input.key, "Return" | "space")
            && (pane.read(cx).on_empty() || pane.read(cx).on_restore())
        {
            // A focused button takes Return and Space in every preset, as a click.
            Some("activate")
        } else {
            let held = window.modifiers();
            let table = match self.keyboard.lookup(
                preset,
                if menu_open {
                    KeyContext::Menu
                } else {
                    KeyContext::Listing
                },
                event,
                held,
                window.layout_mirrored(),
            ) {
                Match::Action(action) => Some(action),
                _ => None,
            };
            if menu_open {
                table
            } else {
                use crate::window::user_keys::Bound;
                match table {
                    Some(action) => match self.user_override(preset, event, held, action) {
                        None => Some(action),
                        Some(Some(Bound::Builtin(user))) => Some(user),
                        Some(_) => None,
                    },
                    None => match self.user_key(preset, event, held) {
                        Some(Bound::Builtin(user)) => Some(user),
                        _ => None,
                    },
                }
            }
        };
        // The window's Settings chord is not the Trash view's to operate, so it reaches the window.
        if !menu_open && action == Some("settings") {
            return false;
        }
        if let Some(action) = action {
            if menu_open {
                self.trash_menu_action(action, window, cx);
            } else {
                pane.update(cx, |pane, cx| pane.action(action, event.is_held, cx));
            }
        } else if !menu_open {
            pane.update(cx, |pane, cx| pane.action("", event.is_held, cx));
        }
        self.flush_trash(window, cx);
        true
    }

    pub(super) fn forward_trash_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action == "quit" {
            self.close(window, cx);
            return;
        }
        if action == "windowNew" {
            self.new_window();
            return;
        }
        if crate::dual::focuses_pane(action) {
            self.focus_drawn_pane(action, window, cx);
            return;
        }
        if self.operation_action(action, cx) {
            return;
        }
        if self.settings_action(action, window, cx) {
            return;
        }
        if action == "sidebar" {
            self.toggle_sidebar(window, cx);
            return;
        }
        if action == "pathBar" {
            self.chrome_action("pathBar", window, cx);
            return;
        }
        let Some(action) = keys::PRESET_KEYS
            .iter()
            .chain(keys::SHARED_KEYS)
            .map(|row| row.action)
            .chain(keys::DIGITS.iter().map(|row| row.action))
            .find(|candidate| *candidate == action)
        else {
            return;
        };
        let event = ActionEvent {
            action,
            context: KeyContext::Listing,
            seat: Default::default(),
            pair_armed: false,
        };
        self.dispatch(Order::Action(event), window, cx);
    }
}
