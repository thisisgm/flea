//! The rail's keys while it holds focus: the sidebar toggle, the eject mark and Ctrl+E, then the row cursor.
use super::*;
use gpui::KeyDownEvent;

impl Shell {
    pub(crate) fn rail_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        use crate::window::{input::Dispatch, user_keys::Bound};
        use flea::keys::{sequence::Seat, Match};
        let Some(join) = &self.rail else {
            return None;
        };
        let focused =
            self.dual_focus.rail.contains_focused(window, cx) || join.focus_pending == Some(true);
        let producer = join.places.clone();
        if focused && producer.read(cx).rename_index().is_some() {
            producer.update(cx, |producer, _| producer.side = self.focus_side);
            return Some(producer.update(cx, |producer, cx| producer.rename_key(event, cx)));
        }
        let context = if focused {
            flea::keys::Context::Rail
        } else {
            self.keyboard.context
        };
        if context == flea::keys::Context::Listing {
            return None;
        }
        let name = flea::keys::preset(self.key_preset());
        let held = window.modifiers();
        let action = self
            .keyboard
            .lookup(name, context, event, held, window.layout_mirrored());
        // Only the two actions shared with the listing take user bindings here. Rail navigation keeps its own keys.
        let shared = match action {
            Match::Action("sidebar") => Some("sidebar"),
            Match::Action("addNetwork") if focused => Some("addNetwork"),
            Match::Unbound if focused => (self.keyboard.lookup(
                name,
                flea::keys::Context::Listing,
                event,
                held,
                window.layout_mirrored(),
            ) == Match::Action("sidebar"))
            .then_some("sidebar"),
            _ => None,
        };
        let custom = if let Some(action) = shared.filter(|_| focused) {
            self.user_override(name, event, held, action)
        } else if focused && action == Match::Unbound {
            self.user_key(name, event, held)
                .filter(|bound| matches!(bound, Bound::Builtin("sidebar" | "addNetwork")))
                .map(Some)
        } else {
            None
        };
        if let Some(custom) = custom {
            self.keyboard.disarm();
            if let Some(action) = custom.and_then(|bound| bound.dispatch(self, event, window, cx)) {
                self.run_key_action(action, Seat::default(), false, false, window, cx);
            }
            return Some(true);
        }
        if let Some(action) = shared {
            let action = crate::window::input::ActionEvent::bare(action, context);
            self.dispatch(Order::Action(action), window, cx);
            return Some(true);
        }
        if matches!(action, Match::Action(name) if matches!(name,
            "focusNext" | "focusPrevious" | "focusPreview" | "keymapSheet" |
            "pathBar" | "windowNew" | "reload" | "openTerminal" | "settings" |
            "copydirpath") || name.starts_with("tab") || name.starts_with("textSize"))
        {
            // U03/U26 retain the registered stop order and consecutive dual pane stops.
            return None;
        }
        if !focused {
            return None;
        }
        producer.update(cx, |producer, _| producer.side = self.focus_side);
        // RailKeys.act: any other rail key ends a device open's claim on focus.
        if let Some(join) = &mut self.rail {
            join.focus_on_open = None;
        }
        let stroke = &event.keystroke;
        let plain =
            !(stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform);
        if producer.update(cx, |producer, cx| {
            producer.mark_key(
                crate::window::input::reading(&stroke.key, window.layout_mirrored()),
                plain,
                cx,
            )
        }) {
            return Some(true);
        }
        let seat = Seat {
            focus: 2,
            cursor: producer.read(cx).cursor().unwrap_or(0),
            ..Seat::default()
        };
        if let Dispatch::Action(action) = self.keyboard.resolve(
            name,
            event,
            window.modifiers(),
            window.layout_mirrored(),
            seat,
        ) {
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
                if self.focus_side == side && self.flash_covers(side) {
                    let effects = self.operations.archive.flash.close();
                    self.archive_effects(side, effects, window, cx);
                }
            } else {
                producer.update(cx, |producer, cx| producer.key_action(action, cx));
            }
        }
        Some(true)
    }

    pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(join) = &self.rail else { return };
        if join.host.read(cx).rail.mode() == Mode::Overlay {
            return;
        }
        let hide = join.host.read(cx).rail.mode() != Mode::Hidden;
        let patch = Json::Obj(vec![(
            "places".into(),
            Json::Obj(vec![(
                "rail".into(),
                Json::Str(if hide { "hidden" } else { "shown" }.into()),
            )]),
        )]);
        self.change_settings(patch, window, cx);
    }
}
