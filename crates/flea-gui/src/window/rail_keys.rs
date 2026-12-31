//! The rail's keys while it holds focus: rename, the eject mark, window shortcuts and the row cursor.
use super::*;
use crate::g2::archive_flash::Cover;
use gpui::KeyDownEvent;

pub(crate) fn window_action(action: &str) -> bool {
    matches!(
        action,
        "focusNext"
            | "focusPrevious"
            | "focusPreview"
            | "keymapSheet"
            | "commandPalette"
            | "pathBar"
            | "windowNew"
            | "reload"
            | "openTerminal"
            | "settings"
            | "copydirpath"
    ) || action.starts_with("tab")
        || action.starts_with("textSize")
        || flea::keys::actions::is_window_command(action)
}

fn rail_owns(action: &str) -> bool {
    matches!(
        action,
        "cursorDown"
            | "cursorUp"
            | "cursorFirst"
            | "cursorLast"
            | "open"
            | "pageForward"
            | "rename"
            | "menu"
            | "preview"
            | "eject"
            | "escape"
            | "focusNext"
            | "focusPrevious"
            | "focusPreview"
    )
}

impl Shell {
    pub(crate) fn rail_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        use crate::window::{
            input::{shortcut_action, Dispatch},
            user_keys::Bound,
        };
        use flea::keys::{sequence::Seat, Match};
        let join = self.rail.as_mut()?;
        if !self.dual_focus.rail.contains_focused(window, cx) && join.focus_pending != Some(true) {
            return None;
        }
        let producer = join.places.clone();
        producer.update(cx, |producer, _| producer.side = self.focus_side);
        if producer.read(cx).rename_index().is_some() {
            return Some(producer.update(cx, |producer, cx| producer.rename_key(event, cx)));
        }
        let stroke = &event.keystroke;
        let plain =
            !(stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform);
        let mirrored = window.layout_mirrored();
        if producer.update(cx, |producer, cx| {
            let key = crate::window::input::reading(&stroke.key, mirrored);
            producer.mark_key(key, plain, cx)
                || (plain && !stroke.modifiers.shift && producer.heading_key(key, cx))
        }) {
            join.focus_on_open = None;
            join.ranks.keep_keyboard();
            return Some(true);
        }
        let context = flea::keys::Context::Rail;
        let name = flea::keys::preset(self.key_preset());
        let held = window.modifiers();
        let action = self.keyboard.lookup(name, context, event, held, mirrored);
        let owns = rail_owns(action.action());
        let listing = (!owns).then(|| self.listing_shortcut(event, window));
        let listing_custom = listing.and_then(|table| self.shortcut_override(table, event, held));
        if let Some(table) = listing {
            let pane = shortcut_action(table, listing_custom.as_ref());
            if self.view == crate::window::startup::View::Dual && crate::dual::focuses_pane(pane) {
                if let Some(join) = &mut self.rail {
                    join.focus_pending = None;
                    join.focus_on_open = None;
                    join.ranks.keep_keyboard();
                }
                self.focus_drawn_pane(pane, window, cx);
                return Some(true);
            }
            if crate::window::input::pane_action(pane) {
                if let Some(join) = &mut self.rail {
                    join.focus_pending = None;
                    join.focus_on_open = None;
                    join.ranks.keep_keyboard();
                }
                self.chrome_pane_action(pane, event, window, cx);
                return Some(true);
            }
        }
        // The sidebar can take a listing chord while the rail keeps its navigation keys.
        let custom = if listing == Some(action) {
            listing_custom
        } else if !owns {
            self.shortcut_override(action, event, held)
        } else {
            None
        };
        let custom = custom.filter(|bound| match action {
            Match::Action("sidebar" | "addNetwork") => true,
            Match::Action(action) if flea::keys::actions::is_window_command(action) => true,
            Match::Action(_) => matches!(bound, Some(Bound::Builtin("sidebar"))),
            Match::Unbound => matches!(bound, Some(Bound::Builtin("sidebar" | "addNetwork"))),
            Match::Suppressed => false,
        });
        if let Some(custom) = custom {
            self.keyboard.disarm();
            // Consume a removal or a replacement even when its target needs listing focus.
            if let Some(Bound::Builtin(action)) = custom
                && (window_action(action)
                    || matches!(
                        action,
                        "sidebar"
                            | "addNetwork"
                            | "viewList"
                            | "viewColumns"
                            | "viewGrid"
                            | "viewDual"
                    ))
            {
                self.run_key_action(action, Seat::default(), false, false, window, cx);
            }
            return Some(true);
        }
        if let Match::Action(action @ ("sidebar" | "addNetwork")) = action {
            let action = crate::window::input::ActionEvent::bare(action, context);
            self.dispatch(Order::Action(action), window, cx);
            return Some(true);
        }
        if matches!(action, Match::Action(action) if window_action(action)) {
            // U03/U26 retain the registered stop order and consecutive dual pane stops.
            return None;
        }
        // RailKeys.act: any other rail key ends an earlier open's claim on focus, even one not routed yet.
        if let Some(join) = &mut self.rail {
            join.focus_on_open = None;
            join.ranks.keep_keyboard();
        }
        let seat = Seat {
            focus: 2,
            cursor: producer.read(cx).cursor().unwrap_or(0),
            ..Seat::default()
        };
        if let Dispatch::Action(action) = self.keyboard.resolve(name, event, held, mirrored, seat) {
            if action == "eject" {
                // RailKeys.act: Ctrl+E from the rail releases the cursor row.
                self.release_device(false, cx);
            } else if action == "escape" {
                self.rail_focus(false, cx);
                // The list stop is the page covering the folder when one does (S11J-7).
                window.focus(&self.overlay_return_focus(cx), cx);
                self.keyboard.context = flea::keys::Context::Listing;
                // v0.3.12 FlashView.qml: Escape closes a flash covering this pane even after Tab gave the rail its keys.
                let side = self.operations.archive.flash_side;
                if self.focus_side == side && self.held_cover(side, cx) == Some(Cover::Flash) {
                    self.close_flash(side, window, cx);
                }
            } else {
                producer.update(cx, |producer, cx| producer.key_action(action, cx));
            }
        }
        Some(true)
    }

    pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::window::startup::Settings;

        let Some(join) = &self.rail else { return };
        let settings = &self.launch.settings;
        let configured = Settings::configured_rail(&settings.data);
        if configured == Mode::Overlay {
            if !settings.rail_dock_fits(self.rail_window_width(window), self.view, self.dual_min())
            {
                self.toggle_overlay_sidebar(window, cx);
                return;
            }
            let pin = !settings.rail_pinned;
            self.launch.settings.rail_pinned = pin;
            if !pin && self.dual_focus.rail.contains_focused(window, cx) {
                window.focus(&self.overlay_return_focus(cx), cx);
                self.keyboard.context = flea::keys::Context::Listing;
            }
            self.sync_rail(window, cx);
            cx.notify();
            return;
        }
        let hide = join.host.read(cx).rail.shown();
        let patch = Json::Obj(vec![(
            "places".into(),
            Json::Obj(vec![(
                "rail".into(),
                Json::Str(if hide { "hidden" } else { "shown" }.into()),
            )]),
        )]);
        self.change_settings(patch, window, cx);
        self.sync_rail(window, cx);
        if !hide
            && self
                .rail
                .as_ref()
                .is_some_and(|join| join.host.read(cx).rail.mode() == Mode::Overlay)
        {
            self.toggle_overlay_sidebar(window, cx);
        }
    }

    fn toggle_overlay_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dual_focus.rail.contains_focused(window, cx) {
            window.focus(&self.overlay_return_focus(cx), cx);
            self.keyboard.context = flea::keys::Context::Listing;
        } else {
            window.focus(&self.dual_focus.rail, cx);
            self.keyboard.context = flea::keys::Context::Rail;
        }
        self.sync_rail(window, cx);
        cx.notify();
    }
}
